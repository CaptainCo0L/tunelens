//! The external tools TuneLens found on this machine, and the one way to run them.
//!
//! Arguments are always passed as a list (never through a shell) and every run has a timeout
//! after which the process is killed. See ADR 0002.

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::OnceLock;
use std::thread;
use std::time::{Duration, Instant};

/// Kept in step with Cargo.lock by a test (tests/toolchain.rs).
pub const LOFTY_VERSION: &str = "0.25.5";

pub struct ToolResult {
    /// None when the process was killed on timeout.
    pub code: Option<i32>,
    pub stdout: Vec<u8>,
    pub stderr: String,
}

impl ToolResult {
    pub fn ok(&self) -> bool {
        self.code == Some(0)
    }

    pub fn stderr_tail(&self, lines: usize) -> String {
        let all: Vec<&str> = self.stderr.trim().lines().collect();
        all[all.len().saturating_sub(lines)..].join("\n")
    }
}

/// Pass paths to FFmpeg as file: URLs so names starting with '-' or containing ':' can't be
/// read as options or protocols.
pub fn media_url(path: &Path) -> String {
    let absolute = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
    format!("file:{}", absolute.display())
}

/// Folders to look for FFmpeg in, in order: beside the app (a copy the user put there), PATH,
/// then where Windows package managers install it. The last matter for a GUI started from
/// Explorer, whose PATH may predate the install. Variables that aren't set add nothing, so
/// elsewhere this is just PATH.
fn search_dirs(exe_dir: Option<&Path>, env: &impl Fn(&str) -> Option<OsString>) -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = exe_dir.map(Path::to_path_buf).into_iter().collect();
    if let Some(path) = env("PATH") {
        dirs.extend(std::env::split_paths(&path));
    }
    let var = |key: &str| env(key).map(PathBuf::from);
    if let Some(local) = var("LOCALAPPDATA") {
        let winget = local.join("Microsoft").join("WinGet");
        dirs.push(winget.join("Links"));
        // Packages\<id>_<source>\<archive folder>\bin, e.g. Gyan.FFmpeg's ffmpeg-9.0-full_build.
        let packages = std::fs::read_dir(winget.join("Packages"))
            .into_iter()
            .flatten();
        for package in packages.flatten() {
            if package
                .file_name()
                .to_string_lossy()
                .to_lowercase()
                .contains("ffmpeg")
            {
                let builds = std::fs::read_dir(package.path()).into_iter().flatten();
                dirs.extend(builds.flatten().map(|build| build.path().join("bin")));
            }
        }
    }
    if let Some(files) = var("ProgramFiles") {
        dirs.push(files.join("WinGet").join("Links"));
    }
    if let Some(profile) = var("USERPROFILE") {
        dirs.push(profile.join("scoop").join("shims"));
    }
    if let Some(data) = var("ProgramData") {
        dirs.push(data.join("chocolatey").join("bin"));
    }
    dirs
}

fn find(name: &str, dirs: &[PathBuf]) -> Option<PathBuf> {
    let exe = format!("{name}{}", std::env::consts::EXE_SUFFIX);
    dirs.iter()
        .map(|dir| dir.join(&exe))
        .find(|candidate| candidate.is_file())
}

#[derive(Clone, Debug, Default)]
pub struct Toolchain {
    pub ffprobe: Option<PathBuf>,
    pub ffmpeg: Option<PathBuf>,
    versions: OnceLock<BTreeMap<String, Option<String>>>,
}

impl Toolchain {
    pub fn new(ffprobe: Option<PathBuf>, ffmpeg: Option<PathBuf>) -> Self {
        Self {
            ffprobe,
            ffmpeg,
            versions: OnceLock::new(),
        }
    }

    pub fn detect() -> Self {
        let exe = std::env::current_exe().ok();
        Self::detect_in(exe.as_deref().and_then(Path::parent), |key| {
            std::env::var_os(key)
        })
    }

    /// `detect` with the app's folder and the environment given, for tests.
    pub fn detect_in(exe_dir: Option<&Path>, env: impl Fn(&str) -> Option<OsString>) -> Self {
        let dirs = search_dirs(exe_dir, &env);
        Self::new(find("ffprobe", &dirs), find("ffmpeg", &dirs))
    }

    /// Run a tool with a timeout; stdout and stderr are drained on their own threads so a
    /// chatty process can't block on a full pipe.
    pub fn run(&self, executable: &Path, args: &[&str], timeout: Duration) -> ToolResult {
        let child = Command::new(executable)
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn();
        let mut child = match child {
            Ok(child) => child,
            Err(e) => {
                return ToolResult {
                    code: None,
                    stdout: Vec::new(),
                    stderr: e.to_string(),
                };
            }
        };
        let mut out = child.stdout.take().expect("piped stdout");
        let mut err = child.stderr.take().expect("piped stderr");
        let out_reader = thread::spawn(move || {
            let mut buf = Vec::new();
            let _ = out.read_to_end(&mut buf);
            buf
        });
        let err_reader = thread::spawn(move || {
            let mut buf = Vec::new();
            let _ = err.read_to_end(&mut buf);
            buf
        });
        let deadline = Instant::now() + timeout;
        let code = loop {
            match child.try_wait() {
                Ok(Some(status)) => break status.code(),
                Ok(None) if Instant::now() < deadline => thread::sleep(Duration::from_millis(5)),
                _ => {
                    let _ = child.kill();
                    let _ = child.wait();
                    break None;
                }
            }
        };
        let stdout = out_reader.join().unwrap_or_default();
        let mut stderr =
            String::from_utf8_lossy(&err_reader.join().unwrap_or_default()).into_owned();
        if code.is_none() {
            stderr = format!("timed out after {}s", timeout.as_secs_f64());
        }
        ToolResult {
            code,
            stdout,
            stderr,
        }
    }

    /// Tool versions for the report's provenance, looked up once.
    pub fn versions(&self) -> &BTreeMap<String, Option<String>> {
        self.versions.get_or_init(|| {
            let mut out = BTreeMap::from([("lofty".to_owned(), Some(LOFTY_VERSION.to_owned()))]);
            for (name, exe) in [("ffprobe", &self.ffprobe), ("ffmpeg", &self.ffmpeg)] {
                let version = exe.as_ref().and_then(|exe| {
                    let result = self.run(exe, &["-version"], Duration::from_secs(10));
                    let text = String::from_utf8_lossy(&result.stdout).into_owned();
                    let after = text.split("version ").nth(1)?;
                    after.split_whitespace().next().map(str::to_owned)
                });
                out.insert(name.to_owned(), version);
            }
            out
        })
    }
}
