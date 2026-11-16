//! The ratatui app: library list on the left, report tabs on the right.
//!
//! The library, its reports and the background analysis live in `tunelens::session::Session`;
//! `App` holds only what the terminal view needs (selection, filter, tab, prompt) and turns
//! the session's status into words.

use std::io;
use std::path::{Path, PathBuf};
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
use tunelens::report::Report;
use tunelens::session::{AnalyzeError, ExportError, FileEntry, FileState, Session, Status};
use tunelens::toolchain::Toolchain;

struct Prompt {
    title: &'static str,
    input: String,
}

pub struct App {
    session: Session,
    filter: String,
    filtering: bool,
    selected: usize,
    tab: usize,
    detail_scroll: u16,
    notice: Option<String>,
    prompt: Option<Prompt>,
    export_dir: PathBuf,
    pub quit: bool,
}

impl App {
    pub fn new(toolchain: Toolchain, start: Option<PathBuf>) -> Self {
        let mut app = Self {
            session: Session::new(toolchain),
            filter: String::new(),
            filtering: false,
            selected: 0,
            tab: 0,
            detail_scroll: 0,
            notice: None,
            prompt: None,
            export_dir: std::env::current_dir().unwrap_or_else(|_| ".".into()),
            quit: false,
        };
        let toolchain = app.session.toolchain();
        let missing: Vec<&str> = [
            ("ffprobe", &toolchain.ffprobe),
            ("ffmpeg", &toolchain.ffmpeg),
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

    pub fn set_export_dir(&mut self, dir: &Path) {
        self.export_dir = dir.to_path_buf();
    }

    /// Load a library (folder) or a single file, dropping everything from the previous one.
    pub fn open(&mut self, path: &Path) {
        self.session.open(path);
        self.selected = 0;
        self.detail_scroll = 0;
    }

    fn analyze_all(&mut self) {
        match self.session.analyze_all() {
            Ok(()) => {}
            Err(AnalyzeError::Busy) => {
                self.notice = Some("Already analyzing: Esc to cancel.".into())
            }
            Err(AnalyzeError::NothingPending) => {
                self.notice = Some("Everything in this library is already analyzed.".into())
            }
        }
    }

    /// Apply the session's background results, and analyze the selected file if it's pending.
    pub fn pump(&mut self) {
        self.session.poll();
        if let Some(path) = self.selected_entry().map(|e| e.path.clone()) {
            self.session.focus(&path);
        }
    }

    /// Pump until nothing runs in the background (or the timeout passes).
    pub fn settle(&mut self, timeout: Duration) {
        let deadline = Instant::now() + timeout;
        loop {
            self.pump();
            if !self.session.busy() || Instant::now() >= deadline {
                return;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn status_text(&self) -> String {
        match self.session.status() {
            Status::Ready => "Ready".into(),
            Status::Scanning { found } => format!("Scanning… {} so far", files(found)),
            Status::Scanned { files: 0 } => {
                "No audio files here. Press d to open another folder.".into()
            }
            Status::Scanned { files: 1 } => "1 file.".into(),
            Status::Scanned { files: n } => {
                format!("{}. Press r to analyze all of them.", files(n))
            }
            Status::Analyzing {
                cancelling: true, ..
            } => "Cancelling…".into(),
            Status::Analyzing { done, total, .. } => {
                format!("Analyzing {done} of {total}. Esc cancels.")
            }
            Status::Cancelled { analyzed, files: n } => {
                format!("Cancelled. {analyzed} of {} analyzed.", files(n))
            }
            Status::Finished { analyzed } => format!("Analyzed {}.", files(analyzed)),
        }
    }

    // ---------- selection ----------

    fn visible(&self) -> Vec<usize> {
        let needle = self.filter.to_lowercase();
        let files = self.session.files();
        (0..files.len())
            .filter(|&i| {
                needle.is_empty()
                    || files[i]
                        .path
                        .file_name()
                        .is_some_and(|n| n.to_string_lossy().to_lowercase().contains(&needle))
            })
            .collect()
    }

    fn selected_entry(&self) -> Option<&FileEntry> {
        self.visible()
            .get(self.selected)
            .map(|&i| &self.session.files()[i])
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
                self.session.cancel();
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
                } else {
                    self.session.cancel();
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
        self.notice = Some(match self.session.export(&self.export_dir) {
            Ok((target, count)) => format!("Exported {count} reports to {}", target.display()),
            Err(ExportError::NothingAnalyzed) => "Nothing analyzed yet: press R first.".into(),
            Err(ExportError::Io(e)) => format!("Export failed: {e}"),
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
            None => Line::from(format!(" {}", self.status_text())).fg(theme::MUTE),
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
        let library = self.session.library().map_or_else(
            || "no library open".to_owned(),
            |p| f::clean(&p.display().to_string()),
        );
        let left = Line::from(vec![
            Span::from(" TuneLens").bold(),
            Span::styled(format!("   {library}"), Style::new().fg(theme::MUTE)),
        ]);
        let (mut clean, mut warned, mut problems, mut pending) = (0, 0, 0, 0);
        for file in self.session.files() {
            match self.session.report(&file.path).map(|r| ui::worst(r).0) {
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
                format!("{} of {}  ", visible.len(), self.session.files().len()),
                Style::new().fg(theme::MUTE),
            ));
            title.push(Span::styled(
                format!("/{}{} ", self.filter, if self.filtering { "▏" } else { "" }),
                Style::new().fg(theme::CAUTION),
            ));
        } else {
            title.push(Span::styled(
                format!("{} ", f::thousands(self.session.files().len() as u64)),
                Style::new().fg(theme::MUTE),
            ));
        }
        let block = Block::new()
            .borders(Borders::RIGHT)
            .border_style(Style::new().fg(theme::RULE))
            .title(Line::from(title));
        if self.session.files().is_empty() {
            let hint = if self.session.library().is_some() {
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
            let file = &self.session.files()[i];
            let report = self.session.report(&file.path);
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
            let files = self.session.files();
            let reports: Vec<&Report> = files
                .iter()
                .filter_map(|f| self.session.report(&f.path))
                .collect();
            let lines = ui::audit_lines(files.len(), &reports, width);
            frame.render_widget(Paragraph::new(lines).scroll((self.detail_scroll, 0)), body);
            return;
        }
        let Some(entry) = self.selected_entry() else {
            let hint = if self.session.files().is_empty() {
                "Nothing open yet."
            } else {
                "No file matches the filter."
            };
            frame.render_widget(Paragraph::new(hint).fg(theme::MUTE), body);
            return;
        };
        let Some(report) = self.session.report(&entry.path) else {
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
            app.pump();
        }
        Ok(())
    })();
    ratatui::restore();
    result
}
