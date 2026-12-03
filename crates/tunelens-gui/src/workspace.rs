//! The window's root view: the library on the left, the selected file's report on the
//! right. It owns the `Session` and the view state (selection, filter, tab); the analysis
//! itself runs in the session's threads, and a timer applies its results while it's busy.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use gpui::{
    Action, App, Context, Div, Entity, ExternalPaths, FocusHandle, Focusable, FontWeight,
    PathPromptOptions, ScrollStrategy, SharedString, Stateful, UniformListScrollHandle, Window,
    actions, div, prelude::*, px, uniform_list,
};
use tunelens::present::{self, Tone, Verdict, format as f};
use tunelens::session::{AnalyzeError, ExportError, FileState, Session, Status};
use tunelens::toolchain::Toolchain;

use crate::report_view;
use crate::text_input::TextInput;
use crate::theme::Theme;

actions!(
    tunelens,
    [
        Escape,
        SelectPrevious,
        SelectNext,
        FocusFilter,
        AnalyzeAll,
        Export,
        OpenFolder
    ]
);

/// Show the report tab at this index into `TABS`.
#[derive(Clone, PartialEq, Action)]
#[action(namespace = tunelens, no_json)]
pub struct ShowTab(pub usize);

/// How often the window applies background results while the session is busy.
const POLL: Duration = Duration::from_millis(30);

pub struct Workspace {
    session: Session,
    /// Index into `session.files()`: the selection survives filtering.
    selected: usize,
    /// Index into `TABS`.
    tab: usize,
    filter: Entity<TextInput>,
    list: UniformListScrollHandle,
    polling: bool,
    /// A message that replaces the status line until the next action that sets one.
    notice: Option<(SharedString, Tone)>,
    focus: FocusHandle,
}

impl Workspace {
    pub fn new(toolchain: Toolchain, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let filter = cx.new(|cx| TextInput::new("Filter by name", cx));
        cx.observe(&filter, |this: &mut Self, _, cx| {
            // Keep the selection if it still shows; otherwise move to the first match.
            let visible = this.visible(cx);
            if !visible.contains(&this.selected) {
                this.selected = visible.first().copied().unwrap_or(0);
            }
            cx.notify();
        })
        .detach();
        cx.observe_window_appearance(window, |_, _, cx| cx.notify())
            .detach();
        let missing: Vec<&str> = [
            ("FFprobe", &toolchain.ffprobe),
            ("FFmpeg", &toolchain.ffmpeg),
        ]
        .into_iter()
        .filter(|(_, path)| path.is_none())
        .map(|(name, _)| name)
        .collect();
        let notice = (!missing.is_empty()).then(|| {
            caution(format!(
                "{} not found: TuneLens can show tags, but can't measure audio. Install FFmpeg (winget install Gyan.FFmpeg), then restart TuneLens.",
                missing.join(" and ")
            ))
        });
        let focus = cx.focus_handle();
        window.focus(&focus);
        Self {
            session: Session::new(toolchain),
            selected: 0,
            tab: 0,
            filter,
            list: UniformListScrollHandle::new(),
            polling: false,
            notice,
            focus,
        }
    }

    /// Open a library folder or a single file, dropping the previous one.
    pub fn open(&mut self, path: &Path, _window: &mut Window, cx: &mut Context<Self>) {
        self.session.open(path);
        self.selected = 0;
        self.poll_while_busy(cx);
        cx.notify();
    }

    /// Apply background results until nothing runs, or `timeout` passes. For callers
    /// without the window's timer: tests.
    pub fn settle(&mut self, timeout: Duration, cx: &mut Context<Self>) {
        let deadline = Instant::now() + timeout;
        loop {
            let busy = self.tick();
            if !busy || Instant::now() >= deadline {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        cx.notify();
    }

    /// Apply results and analyze the selected file if it's pending. True while busy.
    fn tick(&mut self) -> bool {
        self.session.poll();
        if let Some(path) = self.selected_path() {
            self.session.focus(&path);
        }
        self.session.busy()
    }

    fn poll_while_busy(&mut self, cx: &mut Context<Self>) {
        if self.polling {
            return;
        }
        self.polling = true;
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(POLL).await;
                let busy = this.update(cx, |this, cx| {
                    let busy = this.tick();
                    cx.notify();
                    if !busy {
                        this.polling = false;
                    }
                    busy
                });
                if !matches!(busy, Ok(true)) {
                    break;
                }
            }
        })
        .detach();
    }

    // ---------- selection ----------

    /// Indices into `session.files()` that pass the filter.
    fn visible(&self, cx: &App) -> Vec<usize> {
        let needle = self.filter.read(cx).content.to_lowercase();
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

    fn selected_path(&self) -> Option<PathBuf> {
        self.session
            .files()
            .get(self.selected)
            .map(|f| f.path.clone())
    }

    /// Select the file at `index` in `session.files()`, scrolling its row into view.
    fn select(&mut self, index: usize, cx: &mut Context<Self>) {
        self.selected = index;
        if let Some(row) = self.visible(cx).iter().position(|&i| i == index) {
            self.list.scroll_to_item(row, ScrollStrategy::Top);
        }
        if let Some(path) = self.selected_path() {
            self.session.focus(&path);
            self.poll_while_busy(cx);
        }
        cx.notify();
    }

    // ---------- drawing ----------

    fn status_text(&self) -> String {
        match self.session.status() {
            Status::Ready => "Open a music folder or a file to begin.".into(),
            Status::Scanning { found } => format!("Scanning… {} found so far", files(found)),
            Status::Scanned { files: 0 } => "No audio files here.".into(),
            Status::Scanned { files: n } => format!("{}.", files(n)),
            Status::Analyzing {
                cancelling: true, ..
            } => "Cancelling…".into(),
            Status::Analyzing { done, total, .. } => format!("Analyzing {done} of {total}…"),
            Status::Cancelled { analyzed, files: n } => {
                format!("Cancelled. {analyzed} of {} analyzed.", files(n))
            }
            Status::Finished { analyzed } => format!("Analyzed {}.", files(analyzed)),
        }
    }

    /// Ask for a folder (or a file) with the system's dialog, then open it.
    fn open_dialog(&mut self, folder: bool, window: &mut Window, cx: &mut Context<Self>) {
        let answer = cx.prompt_for_paths(PathPromptOptions {
            files: !folder,
            directories: folder,
            multiple: false,
            prompt: Some("Open".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(Ok(Some(paths))) = answer.await
                && let Some(path) = paths.into_iter().next()
            {
                this.update_in(cx, |this, window, cx| this.open(&path, window, cx))
                    .ok();
            }
        })
        .detach();
    }

    fn analyze_all(&mut self, cx: &mut Context<Self>) {
        self.notice = match self.session.analyze_all() {
            Ok(()) => None,
            Err(AnalyzeError::Busy) => Some(caution("Already analyzing.")),
            Err(AnalyzeError::NothingPending) => {
                Some(caution("Everything in this library is already analyzed."))
            }
        };
        self.poll_while_busy(cx);
        cx.notify();
    }

    /// Turn true peak on or off for files analyzed from now on.
    fn toggle_true_peak(&mut self, cx: &mut Context<Self>) {
        let on = !self.session.settings().true_peak;
        self.session.set_true_peak(on);
        self.notice = Some(if on {
            (
                "True peak on: files analyzed from now on measure it.".into(),
                Tone::Signal,
            )
        } else {
            caution("True peak off: files analyzed from now on skip it, about twice as fast.")
        });
        cx.notify();
    }

    /// Ask where to save, then export there.
    fn export_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let answer = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Export here".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(Ok(Some(paths))) = answer.await
                && let Some(dir) = paths.into_iter().next()
            {
                this.update(cx, |this, cx| this.export_to(&dir, cx)).ok();
            }
        })
        .detach();
    }

    /// Write every analyzed report to a new JSON file in `dir`, and say how it went.
    pub fn export_to(&mut self, dir: &Path, cx: &mut Context<Self>) {
        self.notice = Some(match self.session.export(dir) {
            Ok((path, n)) => (
                format!(
                    "Saved {} {} to {}",
                    f::thousands(n as u64),
                    if n == 1 { "report" } else { "reports" },
                    path.display()
                )
                .into(),
                Tone::Signal,
            ),
            Err(ExportError::NothingAnalyzed) => {
                caution("Nothing analyzed yet, so there's nothing to export.")
            }
            Err(ExportError::Io(e)) => (format!("Couldn't export: {e}").into(), Tone::Over),
        });
        cx.notify();
    }

    /// Esc: clear the filter if there is one. Otherwise leave the filter, and cancel a
    /// running batch.
    fn escape(&mut self, _: &Escape, window: &mut Window, cx: &mut Context<Self>) {
        if !self.filter.read(cx).content.is_empty() {
            self.filter.update(cx, |input, cx| input.clear(cx));
        } else {
            window.focus(&self.focus);
            self.cancel(cx);
        }
    }

    /// Up/Down: move the selection through the files the filter shows.
    fn step(&mut self, forward: bool, cx: &mut Context<Self>) {
        let visible = self.visible(cx);
        let next = match visible.iter().position(|&i| i == self.selected) {
            Some(row) if forward => visible.get(row + 1),
            Some(row) => row.checked_sub(1).and_then(|r| visible.get(r)),
            None => visible.first(),
        };
        if let Some(&index) = next {
            self.select(index, cx);
        }
    }

    fn cancel(&mut self, cx: &mut Context<Self>) {
        self.session.cancel();
        cx.notify();
    }

    fn top_bar(&self, theme: &Theme, cx: &mut Context<Self>) -> impl IntoElement {
        let library = self.session.library().map_or_else(
            || "No library open".to_owned(),
            |p| f::clean(&p.display().to_string()),
        );
        let (mut clean, mut warned, mut problems) = (0, 0, 0);
        for file in self.session.files() {
            match self.session.report(&file.path).map(Verdict::of) {
                Some(Verdict::Clean) => clean += 1,
                Some(Verdict::Warnings) => warned += 1,
                Some(Verdict::Problems) => problems += 1,
                None => {}
            }
        }
        let count = |n: usize, word: &str, color| {
            (n > 0).then(|| {
                div()
                    .flex()
                    .gap_1()
                    .child(
                        div()
                            .text_color(color)
                            .font_weight(FontWeight::BOLD)
                            .child(f::thousands(n as u64)),
                    )
                    .child(div().text_color(theme.mute).child(word.to_owned()))
            })
        };
        div()
            .flex()
            .items_center()
            .gap_4()
            .px_4()
            .h(px(44.))
            .border_b_1()
            .border_color(theme.rule)
            .child(div().font_weight(FontWeight::BOLD).child("TuneLens"))
            .child(
                div()
                    .flex_1()
                    .text_color(theme.mute)
                    .truncate()
                    .child(library),
            )
            .children(count(clean, "clean", theme.signal))
            .children(count(warned, "with warnings", theme.caution))
            .children(count(problems, "with problems", theme.over))
            .child(div().w(px(8.)))
            .child(
                button("Open folder", "Open folder…", theme, false).on_click(
                    cx.listener(|this, _, window, cx| this.open_dialog(true, window, cx)),
                ),
            )
            .child(
                button("Open file", "Open file…", theme, false).on_click(
                    cx.listener(|this, _, window, cx| this.open_dialog(false, window, cx)),
                ),
            )
            .child(
                button("Export", "Export…", theme, false)
                    .on_click(cx.listener(|this, _, window, cx| this.export_dialog(window, cx))),
            )
            .child({
                let on = self.session.settings().true_peak;
                let state = format!("toggle True peak {}", if on { "on" } else { "off" });
                button(
                    "True peak",
                    if on {
                        "True peak: on"
                    } else {
                        "True peak: off"
                    },
                    theme,
                    false,
                )
                .child(div().debug_selector(move || state))
                .on_click(cx.listener(|this, _, _, cx| this.toggle_true_peak(cx)))
            })
            .child(
                if matches!(self.session.status(), Status::Analyzing { .. }) {
                    button("Cancel", "Cancel", theme, false)
                        .on_click(cx.listener(|this, _, _, cx| this.cancel(cx)))
                } else {
                    button("Analyze all", "Analyze all", theme, true)
                        .on_click(cx.listener(|this, _, _, cx| this.analyze_all(cx)))
                },
            )
    }

    fn library_panel(&self, theme: &Theme, cx: &mut Context<Self>) -> impl IntoElement {
        let visible = self.visible(cx);
        let rows: Vec<Row> = visible
            .iter()
            .map(|&i| {
                let file = &self.session.files()[i];
                let report = self.session.report(&file.path);
                let (marker, color) = match (file.state, report) {
                    (FileState::Analyzing, _) => ("…", theme.signal),
                    (_, Some(r)) => {
                        let verdict = Verdict::of(r);
                        (verdict.marker(), theme.tone(verdict.tone()))
                    }
                    _ => ("·", theme.mute),
                };
                Row {
                    index: i,
                    marker,
                    marker_color: color,
                    name: file
                        .path
                        .file_name()
                        .map_or_else(String::new, |n| f::clean(&n.to_string_lossy())),
                    codec: report
                        .and_then(|r| r.audio.codec.as_deref())
                        .map(present::codec_name)
                        .unwrap_or_default(),
                    rate: report
                        .and_then(|r| r.audio.sample_rate_hz)
                        .map(|hz| format!("{}k", f::trim_number(f64::from(hz) / 1000.0, 1)))
                        .unwrap_or_default(),
                }
            })
            .collect();
        let selected = self.selected;
        let theme = *theme;
        let count = if visible.len() == self.session.files().len() {
            f::thousands(visible.len() as u64)
        } else {
            format!("{} of {}", visible.len(), self.session.files().len())
        };
        let list = uniform_list(
            "library",
            rows.len(),
            cx.processor(move |_this, range: std::ops::Range<usize>, _window, cx| {
                range
                    .map(|n| {
                        let row = &rows[n];
                        let index = row.index;
                        let name = row.name.clone();
                        let marked = format!("marker {} {}", row.marker, row.name);
                        div()
                            .id(("file", index))
                            .debug_selector(move || format!("file {name}"))
                            .flex()
                            .items_center()
                            .gap_2()
                            .px_3()
                            .w_full()
                            .h(px(26.))
                            .when(index == selected, |d| d.bg(theme.select))
                            .when(index != selected, |d| d.hover(|s| s.bg(theme.hover)))
                            .cursor_pointer()
                            .on_click(cx.listener(move |this, _, _, cx| this.select(index, cx)))
                            .child(
                                div()
                                    .debug_selector(move || marked)
                                    .w(px(14.))
                                    .text_color(row.marker_color)
                                    .font_weight(FontWeight::BOLD)
                                    .child(row.marker),
                            )
                            .child(div().flex_1().truncate().child(row.name.clone()))
                            .child(
                                div()
                                    .w(px(76.))
                                    .text_color(theme.mute)
                                    .truncate()
                                    .child(row.codec.clone()),
                            )
                            .child(
                                div()
                                    .w(px(44.))
                                    .flex()
                                    .justify_end()
                                    .text_color(theme.mute)
                                    .child(row.rate.clone()),
                            )
                    })
                    .collect()
            }),
        )
        .track_scroll(self.list.clone())
        .w_full()
        .flex_1();
        let empty = self.session.files().is_empty();
        div()
            .flex()
            .flex_col()
            .w(px(380.))
            .h_full()
            .bg(theme.panel)
            .border_r_1()
            .border_color(theme.rule)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .px_3()
                    .h(px(36.))
                    .child(div().font_weight(FontWeight::BOLD).child("Library"))
                    .child({
                        let selector = format!("count {count}");
                        div()
                            .debug_selector(move || selector)
                            .text_color(theme.mute)
                            .child(count)
                    }),
            )
            .child(
                div()
                    .mx_3()
                    .mb_2()
                    .px_2()
                    .py_1()
                    .rounded_md()
                    .bg(theme.raised)
                    .id("filter")
                    .debug_selector(|| "filter".into())
                    .cursor_text()
                    .on_click(cx.listener(|this, _, window, cx| {
                        window.focus(&this.filter.focus_handle(cx));
                    }))
                    .child(self.filter.clone()),
            )
            .when(empty, |d| {
                d.child(div().px_3().text_color(theme.mute).child(
                    if self.session.library().is_some() {
                        "No audio files here yet."
                    } else {
                        "Open a music folder, or drop one on this window."
                    },
                ))
            })
            .when(!empty, |d| d.child(list))
    }

    fn show_tab(&mut self, tab: usize, cx: &mut Context<Self>) {
        self.tab = tab;
        cx.notify();
    }

    fn tab_bar(&self, theme: &Theme, cx: &mut Context<Self>) -> impl IntoElement {
        let current = self.tab;
        div()
            .flex()
            .items_end()
            .gap_1()
            .px_4()
            .h(px(40.))
            .border_b_1()
            .border_color(theme.rule)
            .children(TABS.iter().enumerate().map(|(n, title)| {
                let active = n == current;
                div()
                    .id(("tab", n))
                    .debug_selector(move || format!("tab {title}"))
                    .px_3()
                    .pb_2()
                    .pt_1()
                    .cursor_pointer()
                    .border_b_2()
                    .border_color(if active {
                        theme.signal
                    } else {
                        gpui::transparent_black()
                    })
                    .text_color(if active { theme.text } else { theme.mute })
                    .hover(|s| s.text_color(theme.text))
                    .on_click(cx.listener(move |this, _, _, cx| this.show_tab(n, cx)))
                    .child(*title)
            }))
    }

    fn report_panel(&self, theme: &Theme, cx: &mut Context<Self>) -> impl IntoElement {
        let quiet = |text: &str| {
            div()
                .text_color(theme.mute)
                .child(text.to_owned())
                .into_any_element()
        };
        let body = if TABS[self.tab] == "Audit" {
            let files = self.session.files();
            let reports: Vec<_> = files
                .iter()
                .filter_map(|f| self.session.report(&f.path))
                .collect();
            report_view::audit(files.len(), &reports, theme)
        } else {
            match self.session.files().get(self.selected) {
                None => quiet("Nothing selected."),
                Some(file) => match self.session.report(&file.path) {
                    None if file.state == FileState::Analyzing => quiet("Analyzing…"),
                    None => quiet("Not analyzed yet."),
                    Some(report) => match TABS[self.tab] {
                        "Details" => report_view::details(report, theme),
                        "Tags" => report_view::tags(report, theme),
                        "Observations" => report_view::observations(report, theme),
                        "Raw tags" => report_view::raw_tags(report, theme),
                        _ => report_view::overview(report, theme),
                    },
                },
            }
        };
        div()
            .flex()
            .flex_col()
            .flex_1()
            .h_full()
            .min_w_0()
            .child(self.tab_bar(theme, cx))
            .child(
                div()
                    .id(("report", self.tab))
                    .flex_1()
                    .overflow_y_scroll()
                    .px_6()
                    .py_5()
                    .child(div().max_w(px(860.)).child(body)),
            )
    }

    fn status_bar(&self, theme: &Theme) -> impl IntoElement {
        let (text, color) = match &self.notice {
            Some((notice, tone)) => (notice.to_string(), theme.tone(*tone)),
            None => (self.status_text(), theme.mute),
        };
        let selector = format!("status {text}");
        div()
            .debug_selector(move || selector)
            .flex()
            .items_center()
            .px_4()
            .h(px(28.))
            .border_t_1()
            .border_color(theme.rule)
            .text_color(color)
            .child(text)
    }
}

/// A toolbar button; `primary` is the one main action, in the signal colour.
fn button(id: &'static str, label: &str, theme: &Theme, primary: bool) -> Stateful<Div> {
    div()
        .id(id)
        .debug_selector(move || format!("button {id}"))
        .px_3()
        .py_1()
        .rounded_md()
        .cursor_pointer()
        .when(primary, |d| {
            d.bg(theme.signal)
                .text_color(theme.background)
                .font_weight(FontWeight::BOLD)
        })
        .when(!primary, |d| {
            d.bg(theme.raised).hover(|s| s.bg(theme.hover))
        })
        .child(label.to_owned())
}

/// The report tabs, in order; keys 1-6 follow this order.
const TABS: [&str; 6] = [
    "Overview",
    "Details",
    "Tags",
    "Observations",
    "Raw tags",
    "Audit",
];

/// One library row, resolved before the list renders.
struct Row {
    index: usize,
    marker: &'static str,
    marker_color: gpui::Hsla,
    name: String,
    codec: String,
    rate: String,
}

fn caution(text: impl Into<SharedString>) -> (SharedString, Tone) {
    (text.into(), Tone::Caution)
}

/// "1 file", "22 files".
fn files(n: usize) -> String {
    format!(
        "{} {}",
        f::thousands(n as u64),
        if n == 1 { "file" } else { "files" }
    )
}

impl Focusable for Workspace {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for Workspace {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::for_appearance(window.appearance());
        self.filter.update(cx, |input, _| {
            input.placeholder_color = theme.mute;
            input.cursor_color = theme.signal;
            input.selection_color = theme.select;
        });
        div()
            .track_focus(&self.focus)
            .key_context("Workspace")
            .on_action(cx.listener(Self::escape))
            .on_action(cx.listener(|this, _: &SelectPrevious, _, cx| this.step(false, cx)))
            .on_action(cx.listener(|this, _: &SelectNext, _, cx| this.step(true, cx)))
            .on_action(cx.listener(|this, ShowTab(n): &ShowTab, _, cx| this.show_tab(*n, cx)))
            .on_action(cx.listener(|this, _: &FocusFilter, window, cx| {
                window.focus(&this.filter.focus_handle(cx));
            }))
            .on_action(cx.listener(|this, _: &AnalyzeAll, _, cx| this.analyze_all(cx)))
            .on_action(cx.listener(|this, _: &Export, window, cx| this.export_dialog(window, cx)))
            .on_action(
                cx.listener(|this, _: &OpenFolder, window, cx| this.open_dialog(true, window, cx)),
            )
            .size_full()
            .flex()
            .flex_col()
            .bg(theme.background)
            .text_color(theme.text)
            .text_size(px(14.))
            .on_drop(cx.listener(|this, paths: &ExternalPaths, window, cx| {
                if let Some(path) = paths.paths().first() {
                    this.open(path, window, cx);
                }
            }))
            .drag_over::<ExternalPaths>(move |style, _, _, _| style.bg(theme.raised))
            .child(self.top_bar(&theme, cx))
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .child(self.library_panel(&theme, cx))
                    .child(self.report_panel(&theme, cx)),
            )
            .child(self.status_bar(&theme))
    }
}
