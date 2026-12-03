//! tunelens-gui [PATH]   the desktop app, optionally opening a library folder or file

// Release builds open no console window beside the app; debug builds keep it for logs.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

use gpui::{
    App, Application, Bounds, TitlebarOptions, WindowBounds, WindowOptions, prelude::*, px, size,
};
use tunelens::toolchain::Toolchain;
use tunelens_gui::Workspace;

fn main() {
    let start = std::env::args_os().nth(1).map(std::path::PathBuf::from);
    Application::new().run(move |cx: &mut App| {
        tunelens_gui::init(cx);
        let bounds = Bounds::centered(None, size(px(1280.), px(800.)), cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            titlebar: Some(TitlebarOptions {
                title: Some("TuneLens".into()),
                ..Default::default()
            }),
            ..Default::default()
        };
        cx.open_window(options, |window, cx| {
            cx.new(|cx| {
                let mut workspace = Workspace::new(Toolchain::detect(), window, cx);
                if let Some(path) = &start {
                    workspace.open(path, window, cx);
                }
                workspace
            })
        })
        .expect("open the window");
        cx.activate(true);
    });
}
