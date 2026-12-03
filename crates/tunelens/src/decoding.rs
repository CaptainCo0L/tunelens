//! decode(): the seam between FFmpeg and measurement.
//!
//! Production adapter: FFmpeg writes raw f32 PCM to a pipe, read in fixed-size chunks. In the
//! same pass a second branch of the decoded audio runs through FFmpeg's ebur128 filter
//! (EBU R128 / ITU-R BS.1770) for loudness and true peak, so each file is decoded once.
//! Test adapter: any SampleStream built in memory (see tests/measure.rs).

use std::io::Read;
use std::path::Path;
use std::process::{Child, ChildStdout, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use crate::measurement::{Loudness, SampleStream};
use crate::toolchain::{Toolchain, media_url};

const CHUNK_FRAMES: usize = 65_536;
/// BS.1770: ebur128 reports this when nothing passes the absolute gate.
const ABSOLUTE_GATE_LUFS: f64 = -70.0;

#[derive(Clone, Debug, PartialEq)]
pub struct DecodeError {
    pub message: String,
    pub detail: Option<String>,
}

impl DecodeError {
    fn new(message: impl Into<String>, detail: Option<String>) -> Self {
        Self {
            message: message.into(),
            detail,
        }
    }

    fn cancelled() -> Self {
        Self::new("Analysis cancelled", None)
    }
}

/// What the decoder reported. Complete only once the stream has been read to the end:
/// FFmpeg exits 0 even after concealing damaged frames, so its error log lines are the only
/// sign of trouble.
#[derive(Debug, Default)]
pub struct Outcome {
    pub error: Option<DecodeError>,
    /// Error and fatal log lines, when decoding finished anyway.
    pub messages: Vec<String>,
    pub loudness: Option<Loudness>,
}

pub struct Decoded<'a> {
    pub stream: SampleStream<Chunks<'a>>,
    pub outcome: Arc<Mutex<Outcome>>,
}

/// Generous: FFmpeg decodes most codecs at well over 50x realtime.
pub fn decode_timeout(duration_seconds: Option<f64>) -> Duration {
    Duration::from_secs_f64(30.0 + duration_seconds.unwrap_or(600.0) * 0.5)
}

pub fn decode<'a>(
    path: &Path,
    toolchain: &Toolchain,
    sample_rate: u32,
    channels: usize,
    timeout: Duration,
    true_peak: bool,
    cancel: Option<&'a AtomicBool>,
) -> Result<Decoded<'a>, DecodeError> {
    let ffmpeg = toolchain
        .ffmpeg
        .as_ref()
        .ok_or_else(|| DecodeError::new("ffmpeg not found", None))?;
    let (channels_arg, rate_arg) = (channels.to_string(), sample_rate.to_string());
    // True peak oversamples 4x, which dominates the decode time; loudness alone is cheap.
    let graph = format!(
        "[0:a:0]asplit=2[pcm][meter];[meter]ebur128={}framelog=quiet[metered]",
        if true_peak { "peak=true:" } else { "" }
    );
    let mut child = Command::new(ffmpeg)
        .args([
            "-nostdin",
            "-hide_banner",
            "-nostats",
            "-loglevel",
            "level+info",
            "-i",
        ])
        .arg(media_url(path))
        .args([
            "-filter_complex",
            &graph,
            // Output 1: PCM for measure(). Force the layout we reshape by: a decoder may
            // output a different channel count or rate than FFprobe reported (e.g. HE-AACv2).
            "-map",
            "[pcm]",
            "-ac",
            &channels_arg,
            "-ar",
            &rate_arg,
            "-f",
            "f32le",
            "-c:a",
            "pcm_f32le",
            "pipe:1",
            // Output 2: the metered branch, discarded; ebur128 logs its summary at the end.
            "-map",
            "[metered]",
            "-f",
            "null",
            "-",
        ]) // fmt: skip
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| DecodeError::new("ffmpeg could not be started", Some(e.to_string())))?;

    let stdout = child.stdout.take().expect("piped stdout");
    let mut stderr = child.stderr.take().expect("piped stderr");
    let log = thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = stderr.read_to_end(&mut buf);
        String::from_utf8_lossy(&buf).into_owned()
    });
    let child = Arc::new(Mutex::new(child));
    let done = Arc::new(AtomicBool::new(false));
    let timed_out = Arc::new(AtomicBool::new(false));
    let watchdog = {
        let (child, done, timed_out) = (
            Arc::clone(&child),
            Arc::clone(&done),
            Arc::clone(&timed_out),
        );
        thread::spawn(move || {
            let deadline = Instant::now() + timeout;
            while !done.load(Ordering::Relaxed) {
                if Instant::now() >= deadline {
                    timed_out.store(true, Ordering::Relaxed);
                    let _ = child.lock().map(|mut c| c.kill());
                    return;
                }
                thread::sleep(Duration::from_millis(20));
            }
        })
    };
    let outcome = Arc::new(Mutex::new(Outcome::default()));
    let chunks = Chunks {
        child,
        stdout,
        log: Some(log),
        watchdog: Some(watchdog),
        done,
        timed_out,
        timeout,
        cancel,
        frame_bytes: 4 * channels,
        true_peak,
        outcome: Arc::clone(&outcome),
        finished: false,
    };
    Ok(Decoded {
        stream: SampleStream {
            sample_rate,
            channels,
            chunks,
        },
        outcome,
    })
}

/// Interleaved f32 chunks read from FFmpeg's stdout; records the outcome when it ends.
pub struct Chunks<'a> {
    child: Arc<Mutex<Child>>,
    stdout: ChildStdout,
    log: Option<JoinHandle<String>>,
    watchdog: Option<JoinHandle<()>>,
    done: Arc<AtomicBool>,
    timed_out: Arc<AtomicBool>,
    timeout: Duration,
    cancel: Option<&'a AtomicBool>,
    frame_bytes: usize,
    true_peak: bool,
    outcome: Arc<Mutex<Outcome>>,
    finished: bool,
}

impl Chunks<'_> {
    fn stop(&mut self) {
        self.done.store(true, Ordering::Relaxed);
        if let Ok(mut child) = self.child.lock() {
            if !matches!(child.try_wait(), Ok(Some(_))) {
                let _ = child.kill();
            }
            let _ = child.wait();
        }
        if let Some(watchdog) = self.watchdog.take() {
            let _ = watchdog.join();
        }
    }

    fn finish(&mut self, error: Option<DecodeError>) {
        self.finished = true;
        let exit = if error.is_none() {
            self.done.store(true, Ordering::Relaxed);
            self.child.lock().ok().and_then(|mut c| c.wait().ok())
        } else {
            None
        };
        self.stop();
        let log = self
            .log
            .take()
            .and_then(|h| h.join().ok())
            .unwrap_or_default();
        let trouble: String = log
            .lines()
            .filter(|l| l.contains("[error]") || l.contains("[fatal]"))
            .collect::<Vec<_>>()
            .join("\n");
        let tail = |text: &str| {
            let chars: Vec<char> = text.chars().collect();
            chars[chars.len().saturating_sub(2000)..]
                .iter()
                .collect::<String>()
        };
        let mut outcome = self.outcome.lock().expect("outcome lock");
        outcome.error = error.or_else(|| {
            if self.timed_out.load(Ordering::Relaxed) {
                Some(DecodeError::new(
                    format!("ffmpeg timed out after {}s", self.timeout.as_secs_f64()),
                    None,
                ))
            } else {
                match exit.and_then(|status| status.code()) {
                    Some(0) => None,
                    code => Some(DecodeError::new(
                        format!(
                            "ffmpeg exited with code {}",
                            code.map_or("?".into(), |c| c.to_string())
                        ),
                        (!trouble.is_empty()).then(|| tail(&trouble)),
                    )),
                }
            }
        });
        if outcome.error.is_none() {
            if !trouble.is_empty() {
                outcome.messages.push(tail(&trouble));
            }
            outcome.loudness = loudness(&log, self.true_peak);
        }
    }
}

impl Iterator for Chunks<'_> {
    type Item = Vec<f32>;

    fn next(&mut self) -> Option<Vec<f32>> {
        if self.finished {
            return None;
        }
        if self.cancel.is_some_and(|c| c.load(Ordering::Relaxed)) {
            self.finish(Some(DecodeError::cancelled()));
            return None;
        }
        let mut buf = vec![0u8; CHUNK_FRAMES * self.frame_bytes];
        let mut filled = 0;
        while filled < buf.len() {
            match self.stdout.read(&mut buf[filled..]) {
                Ok(0) => break,
                Ok(n) => filled += n,
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                Err(_) => break,
            }
        }
        let usable = filled - filled % self.frame_bytes;
        if usable == 0 {
            self.finish(None);
            return None;
        }
        Some(
            buf[..usable]
                .chunks_exact(4)
                .map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]]))
                .collect(),
        )
    }
}

impl Drop for Chunks<'_> {
    fn drop(&mut self) {
        if !self.finished {
            self.stop(); // abandoned mid-stream: don't leave FFmpeg running
        }
    }
}

/// The last value logged after `label` on a summary line ending in `unit`.
fn summary_value(log: &str, label: &str, unit: &str) -> Option<f64> {
    log.lines()
        .rev()
        .map(str::trim)
        .find(|l| l.starts_with(label) && l.split_whitespace().nth(2) == Some(unit))
        .and_then(|l| l.split_whitespace().nth(1)?.parse().ok()) // "-inf" parses too
}

fn loudness(log: &str, true_peak: bool) -> Option<Loudness> {
    let integrated = summary_value(log, "I:", "LUFS")?;
    Some(Loudness {
        integrated_lufs: (integrated > ABSOLUTE_GATE_LUFS).then_some(integrated),
        loudness_range_lu: summary_value(log, "LRA:", "LU")?,
        true_peak_dbtp: if true_peak {
            Some(summary_value(log, "Peak:", "dBFS")?)
        } else {
            None
        },
    })
}
