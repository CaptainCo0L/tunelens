//! A library open in a front end: its files, their reports, and the analysis running in the
//! background. Front ends call the methods below and `poll()` regularly; they never see a
//! thread, a channel or a stale result.

use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread;
use std::time::{Duration, Instant};

use crate::batch;
use crate::export::to_json_array;
use crate::library::scan;
use crate::measurement::MeasurementSettings;
use crate::report::{Report, build_report};
use crate::toolchain::Toolchain;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileState {
    Pending,
    /// Being analyzed, or queued in the running batch.
    Analyzing,
    Analyzed,
    /// Analyzed, with at least one problem (a stage that could not run).
    Problem,
}

#[derive(Clone, Debug)]
pub struct FileEntry {
    pub path: PathBuf,
    pub size: Option<u64>,
    pub state: FileState,
}

/// What the session is doing, for a status line. Front ends choose the words.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    /// Nothing opened yet.
    Ready,
    Scanning {
        found: usize,
    },
    Scanned {
        files: usize,
    },
    Analyzing {
        done: usize,
        total: usize,
        cancelling: bool,
    },
    Cancelled {
        analyzed: usize,
        files: usize,
    },
    Finished {
        analyzed: usize,
    },
}

#[derive(Debug)]
pub enum AnalyzeError {
    /// A batch is already running.
    Busy,
    /// Every file is analyzed already.
    NothingPending,
}

#[derive(Debug)]
pub enum ExportError {
    NothingAnalyzed,
    Io(io::Error),
}

/// Messages from worker threads, tagged with the library generation they belong to:
/// anything from an older library is dropped.
enum Msg {
    Scanned(u64, Vec<(PathBuf, Option<u64>)>),
    ScanDone(u64),
    Finished(u64, PathBuf, Box<Report>),
    Abandoned(u64, PathBuf),
    BatchDone(u64, bool),
    /// A worker's last message, sent even if it panicked: all its results are already queued.
    Exited,
}

struct ExitNotice(Sender<Msg>);

impl Drop for ExitNotice {
    fn drop(&mut self) {
        let _ = self.0.send(Msg::Exited);
    }
}

pub struct Session {
    toolchain: Arc<Toolchain>,
    /// For analyses started from now on; reports made before keep theirs.
    settings: MeasurementSettings,
    tx: Sender<Msg>,
    rx: Receiver<Msg>,
    /// Workers whose `Exited` has not been applied yet.
    workers: usize,
    /// Bumped on every open(); results from workers of an older library are dropped.
    generation: u64,
    library: Option<PathBuf>,
    files: Vec<FileEntry>,
    index: HashMap<PathBuf, usize>,
    reports: HashMap<PathBuf, Report>,
    status: Status,
    scan_cancel: Arc<AtomicBool>,
    batch_cancel: Arc<AtomicBool>,
    /// (done, total) while a batch runs.
    batch: Option<(usize, usize)>,
    focus_cancel: Arc<AtomicBool>,
}

impl Session {
    pub fn new(toolchain: Toolchain) -> Self {
        let (tx, rx) = channel();
        Self {
            toolchain: Arc::new(toolchain),
            settings: MeasurementSettings::default(),
            tx,
            rx,
            workers: 0,
            generation: 0,
            library: None,
            files: Vec::new(),
            index: HashMap::new(),
            reports: HashMap::new(),
            status: Status::Ready,
            scan_cancel: Arc::new(AtomicBool::new(false)),
            batch_cancel: Arc::new(AtomicBool::new(false)),
            batch: None,
            focus_cancel: Arc::new(AtomicBool::new(false)),
        }
    }

    pub fn toolchain(&self) -> &Toolchain {
        &self.toolchain
    }

    pub fn settings(&self) -> &MeasurementSettings {
        &self.settings
    }

    /// Measure true peak in files analyzed from now on. Off, analysis takes about half
    /// as long. Files already analyzed, or under way, keep what they have.
    pub fn set_true_peak(&mut self, on: bool) {
        self.settings.true_peak = on;
    }

    /// The folder or file last opened.
    pub fn library(&self) -> Option<&Path> {
        self.library.as_deref()
    }

    /// Every file found so far, in scan order.
    pub fn files(&self) -> &[FileEntry] {
        &self.files
    }

    pub fn report(&self, path: &Path) -> Option<&Report> {
        self.reports.get(path)
    }

    pub fn status(&self) -> Status {
        self.status
    }

    /// True while anything runs in the background (scan, batch or a focused file), or its
    /// results wait for `poll()`. Once false, the session changes only when called.
    pub fn busy(&self) -> bool {
        self.workers > 0
    }

    /// Open a library folder or a single file, dropping everything from the previous one.
    /// The scan runs in the background; files appear as `poll()` delivers them.
    pub fn open(&mut self, path: &Path) {
        self.scan_cancel.store(true, Ordering::Relaxed);
        self.batch_cancel.store(true, Ordering::Relaxed);
        self.focus_cancel.store(true, Ordering::Relaxed);
        self.generation += 1;
        self.files.clear();
        self.index.clear();
        self.reports.clear();
        self.batch = None;
        self.library = Some(path.to_path_buf());
        self.status = Status::Scanning { found: 0 };
        self.scan_cancel = Arc::new(AtomicBool::new(false));
        let (tx, generation, root, cancel) = (
            self.tx.clone(),
            self.generation,
            path.to_path_buf(),
            Arc::clone(&self.scan_cancel),
        );
        self.spawn(move || {
            let mut found = Vec::new();
            for file in scan(&root) {
                if cancel.load(Ordering::Relaxed) {
                    return;
                }
                let size = std::fs::metadata(&file).ok().map(|m| m.len());
                found.push((file, size));
                if found.len() >= 200 {
                    let _ = tx.send(Msg::Scanned(generation, std::mem::take(&mut found)));
                }
            }
            let _ = tx.send(Msg::Scanned(generation, found));
            let _ = tx.send(Msg::ScanDone(generation));
        });
    }

    /// The user is looking at `path`: analyze it now, if it is pending and no batch runs
    /// (a batch will reach it). Stops the previously focused file's analysis.
    pub fn focus(&mut self, path: &Path) {
        if self.batch.is_some() || self.state(path) != Some(FileState::Pending) {
            return;
        }
        self.focus_cancel.store(true, Ordering::Relaxed);
        self.focus_cancel = Arc::new(AtomicBool::new(false));
        self.set_state(path, FileState::Analyzing);
        let (tx, generation, toolchain, settings, cancel, path) = (
            self.tx.clone(),
            self.generation,
            Arc::clone(&self.toolchain),
            self.settings.clone(),
            Arc::clone(&self.focus_cancel),
            path.to_path_buf(),
        );
        self.spawn(move || {
            let report = build_report(&path, &toolchain, &settings, Some(&cancel));
            let _ = tx.send(if cancel.load(Ordering::Relaxed) {
                Msg::Abandoned(generation, path)
            } else {
                Msg::Finished(generation, path, Box::new(report))
            });
        });
    }

    /// Analyze every pending file on every core. One batch at a time.
    pub fn analyze_all(&mut self) -> Result<(), AnalyzeError> {
        if self.batch.is_some() {
            return Err(AnalyzeError::Busy);
        }
        let todo: Vec<PathBuf> = self
            .files
            .iter()
            .filter(|f| f.state == FileState::Pending)
            .map(|f| f.path.clone())
            .collect();
        if todo.is_empty() {
            return Err(AnalyzeError::NothingPending);
        }
        for path in &todo {
            self.set_state(path, FileState::Analyzing);
        }
        self.batch = Some((0, todo.len()));
        self.status = Status::Analyzing {
            done: 0,
            total: todo.len(),
            cancelling: false,
        };
        self.batch_cancel = Arc::new(AtomicBool::new(false));
        let (tx, generation, toolchain, settings, cancel) = (
            self.tx.clone(),
            self.generation,
            Arc::clone(&self.toolchain),
            self.settings.clone(),
            Arc::clone(&self.batch_cancel),
        );
        self.spawn(move || {
            batch::analyze_all(todo, &toolchain, &settings, 0, &cancel, |path, report| {
                let _ = tx.send(Msg::Finished(generation, path, Box::new(report)));
            });
            let _ = tx.send(Msg::BatchDone(generation, cancel.load(Ordering::Relaxed)));
        });
        Ok(())
    }

    /// Stop the running batch. Files it had not finished become pending again.
    pub fn cancel(&mut self) {
        if let Status::Analyzing { done, total, .. } = self.status {
            self.batch_cancel.store(true, Ordering::Relaxed);
            self.status = Status::Analyzing {
                done,
                total,
                cancelling: true,
            };
        }
    }

    /// Write every analyzed file's report to a new JSON file in `dir`.
    /// Returns its path and how many reports it holds.
    pub fn export(&self, dir: &Path) -> Result<(PathBuf, usize), ExportError> {
        let reports: Vec<Report> = self
            .files
            .iter()
            .filter_map(|f| self.reports.get(&f.path).cloned())
            .collect();
        if reports.is_empty() {
            return Err(ExportError::NothingAnalyzed);
        }
        let name = format!(
            "tunelens-report-{}.json",
            chrono::Local::now().format("%Y%m%d-%H%M%S")
        );
        let target = dir.join(name);
        std::fs::write(&target, to_json_array(&reports)).map_err(ExportError::Io)?;
        Ok((target, reports.len()))
    }

    /// Apply what the workers have delivered. True if anything changed.
    pub fn poll(&mut self) -> bool {
        let mut changed = false;
        while let Ok(msg) = self.rx.try_recv() {
            changed |= self.apply(msg);
        }
        changed
    }

    /// Poll until nothing runs in the background, or `timeout` passes. For callers without
    /// an event loop of their own (tests, benchmarks).
    pub fn settle(&mut self, timeout: Duration) {
        let deadline = Instant::now() + timeout;
        while self.busy() && Instant::now() < deadline {
            if !self.poll() {
                thread::sleep(Duration::from_millis(5));
            }
        }
    }

    fn spawn(&mut self, work: impl FnOnce() + Send + 'static) {
        self.workers += 1;
        let notice = ExitNotice(self.tx.clone());
        thread::spawn(move || {
            let _notice = notice;
            work();
        });
    }

    fn apply(&mut self, msg: Msg) -> bool {
        let current = |g: u64| g == self.generation;
        match msg {
            Msg::Exited => self.workers -= 1,
            Msg::Scanned(g, entries) if current(g) => {
                for (path, size) in entries {
                    self.index.insert(path.clone(), self.files.len());
                    self.files.push(FileEntry {
                        path,
                        size,
                        state: FileState::Pending,
                    });
                }
                self.status = Status::Scanning {
                    found: self.files.len(),
                };
            }
            Msg::ScanDone(g) if current(g) => {
                self.status = Status::Scanned {
                    files: self.files.len(),
                };
            }
            Msg::Abandoned(g, path) if current(g) => self.set_state(&path, FileState::Pending),
            Msg::Finished(g, path, report) if current(g) => {
                let state = if report.problems.is_empty() {
                    FileState::Analyzed
                } else {
                    FileState::Problem
                };
                self.set_state(&path, state);
                self.reports.insert(path, *report);
                if let (Some((done, total)), Status::Analyzing { cancelling, .. }) =
                    (&mut self.batch, self.status)
                {
                    *done += 1;
                    self.status = Status::Analyzing {
                        done: *done,
                        total: *total,
                        cancelling,
                    };
                }
            }
            Msg::BatchDone(g, cancelled) if current(g) => {
                self.batch = None;
                // Files a cancelled batch never reached, or left mid-analysis, are pending again.
                for file in &mut self.files {
                    if file.state == FileState::Analyzing && !self.reports.contains_key(&file.path)
                    {
                        file.state = FileState::Pending;
                    }
                }
                let analyzed = self.reports.len();
                self.status = if cancelled {
                    Status::Cancelled {
                        analyzed,
                        files: self.files.len(),
                    }
                } else {
                    Status::Finished { analyzed }
                };
            }
            _ => return false, // from an older library
        }
        true
    }

    fn state(&self, path: &Path) -> Option<FileState> {
        self.index.get(path).map(|&i| self.files[i].state)
    }

    fn set_state(&mut self, path: &Path, state: FileState) {
        if let Some(&i) = self.index.get(path) {
            self.files[i].state = state;
        }
    }
}
