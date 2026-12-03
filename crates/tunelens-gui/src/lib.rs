//! The TuneLens desktop app: a GPUI window over `tunelens::session::Session`, drawing
//! `tunelens::present`'s view data.

mod meters;
mod report_view;
mod text_input;
mod theme;
mod workspace;

use gpui::{App, KeyBinding};

pub use workspace::Workspace;

/// Key bindings. Call once, before opening a window.
pub fn init(cx: &mut App) {
    use text_input::*;
    let input = Some("TextInput");
    cx.bind_keys([
        KeyBinding::new("backspace", Backspace, input),
        KeyBinding::new("delete", Delete, input),
        KeyBinding::new("left", Left, input),
        KeyBinding::new("right", Right, input),
        KeyBinding::new("shift-left", SelectLeft, input),
        KeyBinding::new("shift-right", SelectRight, input),
        KeyBinding::new("secondary-a", SelectAll, input),
        KeyBinding::new("secondary-v", Paste, input),
        KeyBinding::new("secondary-c", Copy, input),
        KeyBinding::new("secondary-x", Cut, input),
        KeyBinding::new("home", Home, input),
        KeyBinding::new("end", End, input),
        KeyBinding::new("escape", workspace::Escape, None),
    ]);
    use workspace::*;
    // Arrows and Ctrl/Cmd+O work everywhere, the filter included; single keys only outside
    // it, where they'd otherwise be typed. (`!TextInput` checks the whole focus path.)
    let outside_filter = Some("Workspace && !TextInput");
    cx.bind_keys([
        KeyBinding::new("up", SelectPrevious, None),
        KeyBinding::new("down", SelectNext, None),
        KeyBinding::new("secondary-o", OpenFolder, None),
        KeyBinding::new("secondary-shift-o", OpenFile, None),
        KeyBinding::new("tab", FocusNext, Some("Workspace")),
        KeyBinding::new("shift-tab", FocusPrevious, Some("Workspace")),
        KeyBinding::new("/", FocusFilter, outside_filter),
        KeyBinding::new("r", AnalyzeAll, outside_filter),
        KeyBinding::new("e", Export, outside_filter),
        KeyBinding::new("t", ToggleTruePeak, outside_filter),
        // On a focused button or switch, and on the focused tab row.
        KeyBinding::new("enter", Activate, Some("Control")),
        KeyBinding::new("space", Activate, Some("Control")),
        KeyBinding::new("left", PreviousTab, Some("Tabs")),
        KeyBinding::new("right", NextTab, Some("Tabs")),
    ]);
    cx.bind_keys((0..6).map(|n| KeyBinding::new(&(n + 1).to_string(), ShowTab(n), outside_filter)));
}
