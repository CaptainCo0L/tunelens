//! The ratatui app: library list on the left, report tabs on the right.
//!
//! The UI only calls `scan()`, `build_report()` and the JSON export. Work runs on threads
//! that send messages back over a channel; `App` applies them on the UI thread. Analyze-all
//! spreads files across one worker per CPU core.

use std::collections::{HashMap, VecDeque};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use crossterm::event::{self, Event, KeyCode, KeyEvent, KeyEventKind};
use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Color, Style, Stylize};
use ratatui::text::{Line, Span};
use ratatui::widgets::{
    Block, Borders, Cell, Clear, Paragraph, Row, Table, TableState, Tabs, Wrap,
};

use crate::ui::{self, format as f, theme};
use tunelens::export::to_json_array;
use tunelens::library::scan;
use tunelens::report::{Report, build_report};
use tunelens::toolchain::Toolchain;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileState {
    Pending,
    Analyzing,
    Analyzed,
    Problem,
}

#[derive(Clone, Debug)]
pub struct FileEntry {
    pub path: PathBuf,
    pub size: Option<u64>,
    pub state: FileState,
}

/// Messages from worker threads, tagged with the library generation they belong to:
/// anything from an older library is dropped.
enum Msg {
    Scanned(u64, Vec<(PathBuf, Option<u64>)>),
    ScanDone(u64),
    Started(u64, PathBuf),
    Finished(u64, PathBuf, Box<Report>),
    Abandoned(u64, PathBuf),
    BatchDone(u64, bool),
}

struct Prompt {
    title: &'static str,
    input: String,
}

/// Counts live worker threads, so tests (and settle) know when everything has stopped.
struct WorkerGuard(Arc<AtomicUsize>);

impl Drop for WorkerGuard {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

pub struct App {
    toolchain: Arc<Toolchain>,
    tx: Sender<Msg>,
    rx: Receiver<Msg>,
    workers: Arc<AtomicUsize>,
    /// Bumped on every open(); results from workers of an older library are dropped.
    generation: u64,
    library: Option<PathBuf>,
    files: Vec<FileEntry>,
    reports: HashMap<PathBuf, Report>,
    filter: String,
    filtering: bool,
    selected: usize,
    tab: usize,
    detail_scroll: u16,
    status: String,
    notice: Option<String>,
    prompt: Option<Prompt>,
    scan_cancel: Arc<AtomicBool>,
    batch_cancel: Arc<AtomicBool>,
    batch_running: bool,
    batch_total: usize,
    single_cancel: Arc<AtomicBool>,
    export_dir: PathBuf,
    pub quit: bool,
}

impl App {
    pub fn new(toolchain: Toolchain, start: Option<PathBuf>) -> Self {
        let (tx, rx) = channel();
        let mut app = Self {
            toolchain: Arc::new(toolchain),
            tx,
            rx,
            workers: Arc::new(AtomicUsize::new(0)),
            generation: 0,
            library: None,
            files: Vec::new(),
            reports: HashMap::new(),
            filter: String::new(),
            filtering: false,
            selected: 0,
            tab: 0,
            detail_scroll: 0,
            status: "Ready".into(),
            notice: None,
            prompt: None,
            scan_cancel: Arc::new(AtomicBool::new(false)),
            batch_cancel: Arc::new(AtomicBool::new(false)),
            batch_running: false,
            batch_total: 0,
            single_cancel: Arc::new(AtomicBool::new(false)),
            export_dir: std::env::current_dir().unwrap_or_else(|_| ".".into()),
            quit: false,
        };
        let missing: Vec<&str> = [
            ("ffprobe", &app.toolchain.ffprobe),
            ("ffmpeg", &app.toolchain.ffmpeg),
        ]
        .into_iter()
        .filter(|(_, path)| path.is_none())
        .map(|(name, _)| name)
        .collect();
        if !missing.is_empty() {
            app.notice = Some(format!(
                "{} not found on PATH: some features are unavailable.",
                missing.join(", ")
            ));
        }
        if let Some(path) = start {
            app.open(&path);
        }
        app
    }

    // ---------- queries (used by tests) ----------

    pub fn files(&self) -> &[FileEntry] {
        &self.files
    }

    pub fn state_of(&self, path: &Path) -> Option<FileState> {
        self.files.iter().find(|f| f.path == path).map(|f| f.state)
    }

    pub fn notice(&self) -> Option<&str> {
        self.notice.as_deref()
    }

    pub fn set_export_dir(&mut self, dir: &Path) {
        self.export_dir = dir.to_path_buf();
    }

    // ---------- workers ----------

    fn spawn(&self, work: impl FnOnce() + Send + 'static) {
        self.workers.fetch_add(1, Ordering::SeqCst);
        let guard = WorkerGuard(Arc::clone(&self.workers));
        thread::spawn(move || {
            let _guard = guard;
            work();
        });
    }

    /// Load a library (folder) or a single file, dropping everything from the previous one.
    pub fn open(&mut self, path: &Path) {
        self.cancel_work();
        self.generation += 1;
        self.files.clear();
        self.reports.clear();
        self.selected = 0;
        self.detail_scroll = 0;
        self.library = Some(path.to_path_buf());
        self.status = "Scanning…".into();
        self.scan_cancel = Arc::new(AtomicBool::new(false));
        let (tx, generation, root, cancel) = (
            self.tx.clone(),
            self.generation,
            path.to_path_buf(),
            Arc::clone(&self.scan_cancel),
        );
        self.spawn(move || {
            let mut batch = Vec::new();
            for file in scan(&root) {
                if cancel.load(Ordering::Relaxed) {
                    return;
                }
                let size = std::fs::metadata(&file).ok().map(|m| m.len());
                batch.push((file, size));
                if batch.len() >= 200 {
                    let _ = tx.send(Msg::Scanned(generation, std::mem::take(&mut batch)));
                }
            }
            let _ = tx.send(Msg::Scanned(generation, batch));
            let _ = tx.send(Msg::ScanDone(generation));
        });
    }

    fn cancel_work(&mut self) {
        self.scan_cancel.store(true, Ordering::Relaxed);
        self.batch_cancel.store(true, Ordering::Relaxed);
        self.single_cancel.store(true, Ordering::Relaxed);
    }

    fn analyze_selected(&mut self) {
        if self.batch_running {
            return; // the batch will reach it
        }
        let Some(entry) = self.selected_entry() else {
            return;
        };
        if entry.state != FileState::Pending {
            return;
        }
        let path = entry.path.clone();
        self.single_cancel.store(true, Ordering::Relaxed); // stop the previous row's analysis
        self.single_cancel = Arc::new(AtomicBool::new(false));
        let (tx, generation, toolchain, cancel) = (
            self.tx.clone(),
            self.generation,
            Arc::clone(&self.toolchain),
            Arc::clone(&self.single_cancel),
        );
        self.set_state(&path, FileState::Analyzing);
        self.spawn(move || {
            analyze(&tx, generation, &toolchain, &cancel, path);
        });
    }

    fn analyze_all(&mut self) {
        if self.batch_running {
            self.notice = Some("Already analyzing: Esc to cancel.".into());
            return;
        }
        let todo: VecDeque<PathBuf> = self
            .files
            .iter()
            .filter(|f| f.state == FileState::Pending)
            .map(|f| f.path.clone())
            .collect();
        if todo.is_empty() {
            self.notice = Some("Everything in this library is already analyzed.".into());
            return;
        }
        self.batch_running = true;
        self.batch_total = todo.len();
        self.batch_cancel = Arc::new(AtomicBool::new(false));
        let cores = thread::available_parallelism().map_or(2, usize::from);
        let threads = cores.min(todo.len());
        let queue = Arc::new(Mutex::new(todo));
        let remaining = Arc::new(AtomicUsize::new(threads));
        for _ in 0..threads {
            let (tx, generation, toolchain) = (
                self.tx.clone(),
                self.generation,
                Arc::clone(&self.toolchain),
            );
            let (queue, remaining, cancel) = (
                Arc::clone(&queue),
                Arc::clone(&remaining),
                Arc::clone(&self.batch_cancel),
            );
            self.spawn(move || {
                loop {
                    let next = queue.lock().ok().and_then(|mut q| q.pop_front());
                    let Some(path) = next else { break };
                    if cancel.load(Ordering::Relaxed)
                        || !analyze(&tx, generation, &toolchain, &cancel, path)
                    {
                        break;
                    }
                }
                if remaining.fetch_sub(1, Ordering::SeqCst) == 1 {
                    let _ = tx.send(Msg::BatchDone(generation, cancel.load(Ordering::Relaxed)));
                }
            });
        }
    }

    // ---------- messages ----------

    /// Apply worker messages, waiting up to `wait` for the first one.
    pub fn pump(&mut self, wait: Duration) {
        let mut next = self.rx.recv_timeout(wait).ok();
        while let Some(msg) = next {
            self.apply(msg);
            next = self.rx.try_recv().ok();
        }
        self.analyze_selected();
    }

    /// Process messages until every worker has stopped (or the timeout passes).
    pub fn settle(&mut self, timeout: Duration) {
        let deadline = Instant::now() + timeout;
        loop {
            self.pump(Duration::from_millis(10));
            if self.workers.load(Ordering::SeqCst) == 0 {
                self.pump(Duration::ZERO);
                if self.workers.load(Ordering::SeqCst) == 0 {
                    return;
                }
            }
            if Instant::now() >= deadline {
                return;
            }
        }
    }

    fn apply(&mut self, msg: Msg) {
        let current = |g: u64| g == self.generation;
        match msg {
            Msg::Scanned(g, entries) if current(g) => {
                self.files
                    .extend(entries.into_iter().map(|(path, size)| FileEntry {
                        path,
                        size,
                        state: FileState::Pending,
                    }));
                self.status = format!("Scanning… {} so far", files(self.files.len()));
            }
            Msg::ScanDone(g) if current(g) => {
                self.status = if self.files.is_empty() {
                    "No audio files here. Press d to open another folder.".into()
                } else {
                    match self.files.len() {
                        1 => "1 file.".into(),
                        n => format!("{}. Press r to analyze all of them.", files(n)),
                    }
                };
            }
            Msg::Started(g, path) if current(g) => self.set_state(&path, FileState::Analyzing),
            Msg::Abandoned(g, path) if current(g) => self.set_state(&path, FileState::Pending),
            Msg::Finished(g, path, report) if current(g) => {
                let state = if report.problems.is_empty() {
                    FileState::Analyzed
                } else {
                    FileState::Problem
                };
                self.set_state(&path, state);
                self.reports.insert(path, *report);
                if self.batch_running {
                    let done = self
                        .files
                        .iter()
                        .filter(|f| self.reports.contains_key(&f.path))
                        .count();
                    self.status = format!("Analyzing {done} of {}. Esc cancels.", self.batch_total);
                }
            }
            Msg::BatchDone(g, cancelled) if current(g) => {
                self.batch_running = false;
                // Files a cancelled worker never reached, or left mid-analysis, are pending again.
                for file in &mut self.files {
                    if file.state == FileState::Analyzing && !self.reports.contains_key(&file.path)
                    {
                        file.state = FileState::Pending;
                    }
                }
                let done = self
                    .files
                    .iter()
                    .filter(|f| self.reports.contains_key(&f.path))
                    .count();
                self.status = if cancelled {
                    format!("Cancelled. {done} of {} analyzed.", files(self.files.len()))
                } else {
                    format!("Analyzed {}.", files(done))
                };
            }
            _ => {} // from an older library
        }
    }

    fn set_state(&mut self, path: &Path, state: FileState) {
        if let Some(file) = self.files.iter_mut().find(|f| f.path == path) {
            file.state = state;
        }
    }

    // ---------- selection ----------

    fn visible(&self) -> Vec<usize> {
        let needle = self.filter.to_lowercase();
        (0..self.files.len())
            .filter(|&i| {
                needle.is_empty()
                    || self.files[i]
                        .path
                        .file_name()
                        .is_some_and(|n| n.to_string_lossy().to_lowercase().contains(&needle))
            })
            .collect()
    }

    fn selected_entry(&self) -> Option<&FileEntry> {
        self.visible().get(self.selected).map(|&i| &self.files[i])
    }

    fn move_selection(&mut self, delta: isize) {
        let count = self.visible().len();
        if count == 0 {
            return;
        }
        self.selected = self.selected.saturating_add_signed(delta).min(count - 1);
        self.detail_scroll = 0;
    }

    // ---------- keys ----------

    pub fn handle_key(&mut self, key: KeyEvent) {
        if key.kind != KeyEventKind::Press {
            return; // Windows also reports releases
        }
        self.notice = None;
        if let Some(prompt) = &mut self.prompt {
            match key.code {
                KeyCode::Esc => self.prompt = None,
                KeyCode::Enter => {
                    let input = prompt.input.trim().trim_matches('"').to_owned();
                    self.prompt = None;
                    let path = PathBuf::from(input);
                    if path.exists() {
                        self.open(&path);
                    } else {
                        self.notice = Some(format!("Not found: {}", path.display()));
                    }
                }
                KeyCode::Backspace => {
                    prompt.input.pop();
                }
                KeyCode::Char(c) => prompt.input.push(c),
                _ => {}
            }
            return;
        }
        if self.filtering {
            match key.code {
                KeyCode::Esc => {
                    self.filtering = false;
                    self.filter.clear();
                    self.selected = 0;
                }
                KeyCode::Enter => self.filtering = false,
                KeyCode::Backspace => {
                    self.filter.pop();
                    self.selected = 0;
                }
                KeyCode::Char(c) => {
                    self.filter.push(c);
                    self.selected = 0;
                }
                KeyCode::Up | KeyCode::Down => {
                    self.move_selection(if key.code == KeyCode::Up { -1 } else { 1 })
                }
                _ => {}
            }
            return;
        }
        match key.code {
            KeyCode::Char('q') => {
                self.cancel_work();
                self.quit = true;
            }
            KeyCode::Char('o') => {
                self.prompt = Some(Prompt {
                    title: "Open an audio file",
                    input: String::new(),
                })
            }
            KeyCode::Char('d') => {
                self.prompt = Some(Prompt {
                    title: "Open a library folder",
                    input: String::new(),
                })
            }
            KeyCode::Char('r') => self.analyze_all(),
            KeyCode::Char('e') => self.export(),
            KeyCode::Char('/') => self.filtering = true,
            KeyCode::Char('?') => {
                self.notice = Some(
                    "O open file · D library · R analyze all · E export · / filter · Esc cancel · 1–6 tabs · \
                     PgUp/PgDn scroll · Q quit"
                        .into(),
                );
            }
            KeyCode::Char(c @ '1'..='6') => {
                self.tab = c as usize - '1' as usize;
                self.detail_scroll = 0;
            }
            KeyCode::Tab => self.tab = (self.tab + 1) % ui::TAB_TITLES.len(),
            KeyCode::Esc => {
                if !self.filter.is_empty() {
                    self.filter.clear();
                    self.selected = 0;
                } else if self.batch_running {
                    self.batch_cancel.store(true, Ordering::Relaxed);
                    self.status = "Cancelling…".into();
                }
            }
            KeyCode::Up | KeyCode::Char('k') => self.move_selection(-1),
            KeyCode::Down | KeyCode::Char('j') => self.move_selection(1),
            KeyCode::Home => self.move_selection(isize::MIN / 2),
            KeyCode::End => self.move_selection(isize::MAX / 2),
            KeyCode::PageDown => self.detail_scroll = self.detail_scroll.saturating_add(10),
            KeyCode::PageUp => self.detail_scroll = self.detail_scroll.saturating_sub(10),
            _ => {}
        }
    }

    fn export(&mut self) {
        let reports: Vec<Report> = self
            .files
            .iter()
            .filter_map(|f| self.reports.get(&f.path).cloned())
            .collect();
        if reports.is_empty() {
            self.notice = Some("Nothing analyzed yet: press R first.".into());
            return;
        }
        let name = format!(
            "tunelens-report-{}.json",
            chrono::Local::now().format("%Y%m%d-%H%M%S")
        );
        let target = self.export_dir.join(name);
        self.notice = Some(match std::fs::write(&target, to_json_array(&reports)) {
            Ok(()) => format!("Exported {} reports to {}", reports.len(), target.display()),
            Err(e) => format!("Export failed: {e}"),
        });
    }

    // ---------- drawing ----------

    pub fn draw(&mut self, frame: &mut Frame) {
        let [top, gap, main, status, keys] = Layout::vertical([
            Constraint::Length(1),
            Constraint::Length(1),
            Constraint::Fill(1),
            Constraint::Length(1),
            Constraint::Length(1),
        ])
        .areas(frame.area());
        let _ = gap;
        self.draw_title(frame, top);
        let [left, right] = Layout::horizontal([Constraint::Percentage(36), Constraint::Fill(1)])
            .spacing(2)
            .areas(main);
        self.draw_library(frame, left);
        self.draw_detail(frame, right);
        let status_line = match &self.notice {
            Some(notice) => Line::from(format!(" {notice}")).fg(theme::CAUTION),
            None => Line::from(format!(" {}", self.status)).fg(theme::MUTE),
        };
        frame.render_widget(status_line, status);
        let mut hints = vec![Span::from(" ")];
        for (key, action) in [
            ("o", "open file"),
            ("d", "open folder"),
            ("r", "analyze all"),
            ("e", "export"),
            ("/", "filter"),
            ("1–6", "tabs"),
            ("?", "help"),
            ("q", "quit"),
        ] {
            hints.push(Span::styled(key, Style::new().fg(theme::CAUTION).bold()));
            hints.push(Span::styled(
                format!(" {action}   "),
                Style::new().fg(theme::MUTE),
            ));
        }
        frame.render_widget(Line::from(hints), keys);
        if let Some(prompt) = &self.prompt {
            let area = centered(frame.area(), 72, 3);
            frame.render_widget(Clear, area);
            frame.render_widget(
                Paragraph::new(format!("{}▏", prompt.input)).block(
                    Block::bordered()
                        .border_style(Style::new().fg(theme::SIGNAL))
                        .title(format!(" {} ", prompt.title))
                        .title_bottom(Line::from(" Enter opens it   Esc cancels ").fg(theme::MUTE)),
                ),
                area,
            );
        }
    }

    /// App name and library on the left; what the library needs, in colour, on the right.
    fn draw_title(&self, frame: &mut Frame, area: Rect) {
        let library = self.library.as_ref().map_or_else(
            || "no library open".to_owned(),
            |p| f::clean(&p.display().to_string()),
        );
        let left = Line::from(vec![
            Span::from(" TuneLens").bold(),
            Span::styled(format!("   {library}"), Style::new().fg(theme::MUTE)),
        ]);
        let (mut clean, mut warned, mut problems, mut pending) = (0, 0, 0, 0);
        for file in &self.files {
            match self.reports.get(&file.path).map(|r| ui::worst(r).0) {
                Some("!") => problems += 1,
                Some("▲") => warned += 1,
                Some(_) => clean += 1,
                None => pending += 1,
            }
        }
        let mut right = Vec::new();
        for (count, word, color) in [
            (clean, "clean", theme::SIGNAL),
            (warned, "with warnings", theme::CAUTION),
            (problems, "with problems", theme::OVER),
            (pending, "not analyzed", theme::MUTE),
        ] {
            if count > 0 {
                right.push(Span::styled(
                    f::thousands(count),
                    Style::new().fg(color).bold(),
                ));
                right.push(Span::styled(
                    format!(" {word}   "),
                    Style::new().fg(theme::MUTE),
                ));
            }
        }
        let right = Line::from(right);
        let width = right.width() as u16;
        let [l, r] =
            Layout::horizontal([Constraint::Fill(1), Constraint::Length(width)]).areas(area);
        frame.render_widget(left, l);
        frame.render_widget(right, r);
    }

    fn draw_library(&self, frame: &mut Frame, area: Rect) {
        let visible = self.visible();
        let mut title = vec![Span::from(" Library ").bold()];
        if self.filtering || !self.filter.is_empty() {
            title.push(Span::styled(
                format!("{} of {}  ", visible.len(), self.files.len()),
                Style::new().fg(theme::MUTE),
            ));
            title.push(Span::styled(
                format!("/{}{} ", self.filter, if self.filtering { "▏" } else { "" }),
                Style::new().fg(theme::CAUTION),
            ));
        } else {
            title.push(Span::styled(
                format!("{} ", f::thousands(self.files.len() as u64)),
                Style::new().fg(theme::MUTE),
            ));
        }
        let block = Block::new()
            .borders(Borders::RIGHT)
            .border_style(Style::new().fg(theme::RULE))
            .title(Line::from(title));
        if self.files.is_empty() {
            let hint = if self.library.is_some() {
                "No audio files here yet."
            } else {
                "Press d to open a music folder, or o for a single file."
            };
            frame.render_widget(
                Paragraph::new(hint)
                    .fg(theme::MUTE)
                    .wrap(Wrap { trim: true })
                    .block(block),
                area,
            );
            return;
        }
        let rows = visible.iter().map(|&i| {
            let file = &self.files[i];
            let report = self.reports.get(&file.path);
            let (marker, color) = match (file.state, report) {
                (FileState::Analyzing, _) => ("…", theme::SIGNAL),
                (_, Some(report)) => ui::worst(report),
                _ => ("·", theme::MUTE),
            };
            let name = file
                .path
                .file_name()
                .map_or_else(String::new, |n| f::clean(&n.to_string_lossy()));
            let codec = report
                .and_then(|r| r.audio.codec.clone())
                .unwrap_or_default();
            let rate = report
                .and_then(|r| r.audio.sample_rate_hz)
                .map(|hz| format!("{}k", f::trim_number(f64::from(hz) / 1000.0, 1)))
                .unwrap_or_default();
            Row::new([
                Cell::from(Span::styled(marker, Style::new().fg(color).bold())),
                Cell::from(name),
                Cell::from(Span::styled(f::clean(&codec), Style::new().fg(theme::MUTE))),
                Cell::from(Line::from(rate).fg(theme::MUTE).right_aligned()),
            ])
        });
        let table = Table::new(
            rows,
            [
                Constraint::Length(1),
                Constraint::Fill(1),
                Constraint::Length(9),
                Constraint::Length(6),
            ],
        )
        .column_spacing(1)
        .block(block)
        .row_highlight_style(Style::new().bg(theme::SELECT).bold());
        let mut state =
            TableState::default().with_selected((!visible.is_empty()).then_some(self.selected));
        frame.render_stateful_widget(table, area, &mut state);
    }

    fn draw_detail(&self, frame: &mut Frame, area: Rect) {
        let [tabs, rule, body] = Layout::vertical([
            Constraint::Length(1),
            Constraint::Length(1),
            Constraint::Fill(1),
        ])
        .areas(area);
        // Tighten the gaps between tabs, then shorten "Raw tags", before a title falls off.
        let length = |titles: &[&str]| titles.iter().map(|t| t.chars().count() + 2).sum::<usize>();
        let gaps = ui::TAB_TITLES.len() - 1;
        let short = [
            "Overview",
            "Details",
            "Tags",
            "Observations",
            "Raw",
            "Audit",
        ];
        let titles: &[&str] = if length(&ui::TAB_TITLES) + gaps <= tabs.width as usize {
            &ui::TAB_TITLES
        } else {
            &short
        };
        let divider = match (tabs.width as usize).saturating_sub(length(titles)) / gaps {
            3.. => "   ",
            2 => "  ",
            _ => " ",
        };
        let titles = titles.iter().enumerate().map(|(n, t)| {
            Line::from(vec![
                Span::from(format!("{} ", n + 1)).fg(theme::RULE),
                Span::from(*t),
            ])
        });
        frame.render_widget(
            Tabs::new(titles)
                .select(self.tab)
                .style(Style::new().fg(theme::MUTE))
                .highlight_style(Style::new().fg(Color::Reset).bold().underlined())
                .padding("", "")
                .divider(divider),
            tabs,
        );
        frame.render_widget(
            Line::from("─".repeat(rule.width as usize)).fg(theme::RULE),
            rule,
        );
        let width = body.width;
        if self.tab == 5 {
            let reports: Vec<&Report> = self
                .files
                .iter()
                .filter_map(|f| self.reports.get(&f.path))
                .collect();
            let lines = ui::audit_lines(self.files.len(), &reports, width);
            frame.render_widget(Paragraph::new(lines).scroll((self.detail_scroll, 0)), body);
            return;
        }
        let Some(entry) = self.selected_entry() else {
            let hint = if self.files.is_empty() {
                "Nothing open yet."
            } else {
                "No file matches the filter."
            };
            frame.render_widget(Paragraph::new(hint).fg(theme::MUTE), body);
            return;
        };
        let Some(report) = self.reports.get(&entry.path) else {
            let hint = if entry.state == FileState::Analyzing {
                "Analyzing…"
            } else {
                "Not analyzed yet. It starts when you select it; r analyzes the whole library."
            };
            frame.render_widget(
                Paragraph::new(hint)
                    .fg(theme::MUTE)
                    .wrap(Wrap { trim: true }),
                body,
            );
            return;
        };
        let rows = match self.tab {
            0 => return draw_overview(frame, body, report),
            1 => ui::detail_rows(report),
            2 => ui::tag_rows(report),
            4 => ui::raw_rows(report),
            _ => {
                let lines = ui::observation_lines(report, width);
                frame.render_widget(
                    Paragraph::new(lines)
                        .wrap(Wrap { trim: false })
                        .scroll((self.detail_scroll, 0)),
                    body,
                );
                return;
            }
        };
        let rows = rows
            .into_iter()
            .skip(self.detail_scroll as usize)
            .enumerate()
            .map(|(n, (label, value))| {
                if label.is_empty() && !value.spans.is_empty() && value.style.fg.is_none() {
                    // A section heading: the title alone, set off from the rows above.
                    Row::new([Cell::from(value), Cell::from("")]).top_margin(u16::from(n > 0))
                } else {
                    Row::new([
                        Cell::from(Span::styled(label, Style::new().fg(theme::MUTE))),
                        Cell::from(value),
                    ])
                }
            });
        frame.render_widget(
            Table::new(rows, [Constraint::Length(24), Constraint::Fill(1)]),
            body,
        );
    }
}

/// The Overview: what the file is, its levels on one scale, its spectrum, what's notable.
fn draw_overview(frame: &mut Frame, area: Rect, report: &Report) {
    let width = area.width;
    let headline = ui::headline(report);
    let meters = ui::meter_bridge(report, width);
    let spectrum = ui::spectrum_lines(report, width, 9);
    let summary = ui::observation_summary(report, width);
    let mut constraints = vec![
        Constraint::Length(headline.len() as u16),
        Constraint::Length(1),
        Constraint::Length(1),
        Constraint::Length(meters.len() as u16),
    ];
    if spectrum.is_some() {
        constraints.extend([
            Constraint::Length(1),
            Constraint::Length(1),
            Constraint::Length(9),
            Constraint::Length(1),
        ]);
    }
    constraints.extend([
        Constraint::Length(1),
        Constraint::Length(1),
        Constraint::Fill(1),
    ]);
    let areas = Layout::vertical(constraints).split(area);
    frame.render_widget(Paragraph::new(headline), areas[0]);
    frame.render_widget(ui::heading("Levels", width), areas[2]);
    frame.render_widget(Paragraph::new(meters), areas[3]);
    let mut next = 4;
    if let Some(lines) = spectrum {
        frame.render_widget(ui::heading("Spectrum", width), areas[5]);
        frame.render_widget(Paragraph::new(lines), areas[6]);
        frame.render_widget(ui::spectrum_note(report), areas[7]);
        next = 8;
    }
    frame.render_widget(ui::heading("Observations", width), areas[next + 1]);
    frame.render_widget(Paragraph::new(summary), areas[next + 2]);
}

/// "1 file", "22 files".
fn files(n: usize) -> String {
    format!(
        "{} {}",
        f::thousands(n as u64),
        if n == 1 { "file" } else { "files" }
    )
}

/// One file through build_report(); false when cancelled.
fn analyze(
    tx: &Sender<Msg>,
    generation: u64,
    toolchain: &Toolchain,
    cancel: &AtomicBool,
    path: PathBuf,
) -> bool {
    let _ = tx.send(Msg::Started(generation, path.clone()));
    let report = build_report(&path, toolchain, &Default::default(), Some(cancel));
    if cancel.load(Ordering::Relaxed) {
        let _ = tx.send(Msg::Abandoned(generation, path));
        return false;
    }
    let _ = tx.send(Msg::Finished(generation, path, Box::new(report)));
    true
}

fn centered(area: Rect, width: u16, height: u16) -> Rect {
    let width = width.min(area.width);
    Rect::new(
        area.x + (area.width - width) / 2,
        area.y + area.height.saturating_sub(height) / 2,
        width,
        height,
    )
}

/// Run the TUI until the user quits.
pub fn run(start: Option<PathBuf>) -> io::Result<()> {
    let mut app = App::new(Toolchain::detect(), start);
    let mut terminal = ratatui::init();
    let result = (|| {
        while !app.quit {
            terminal.draw(|frame| app.draw(frame))?;
            if event::poll(Duration::from_millis(50))? {
                if let Event::Key(key) = event::read()? {
                    app.handle_key(key);
                }
            }
            app.pump(Duration::ZERO);
        }
        Ok(())
    })();
    ratatui::restore();
    result
}
