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
}
