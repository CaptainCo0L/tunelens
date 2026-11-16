//! Render the real App headless to an HTML "screenshot" (for design review).
//! Usage: cargo run --release --example screenshot -- PATH KEYS OUT.html [COLS ROWS]
//! KEYS is a string of key presses applied after the library settles; "r" analyzes all,
//! "1".."6" switch tabs, "j"/"k" move. Use "_" for none.

use std::fmt::Write as _;
use std::path::PathBuf;
use std::time::Duration;

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::style::{Color, Modifier};
use tunelens::toolchain::Toolchain;
use tunelens_cli::app::App;

/// Windows Terminal's default "Campbell" scheme.
fn css(color: Color, default: &str) -> String {
    let named = |hex: &str| hex.to_owned();
    match color {
        Color::Reset => default.to_owned(),
        Color::Black => named("#0C0C0C"),
        Color::Red => named("#C50F1F"),
        Color::Green => named("#13A10E"),
        Color::Yellow => named("#C19C00"),
        Color::Blue => named("#0037DA"),
        Color::Magenta => named("#881798"),
        Color::Cyan => named("#3A96DD"),
        Color::Gray => named("#CCCCCC"),
        Color::DarkGray => named("#767676"),
        Color::LightRed => named("#E74856"),
        Color::LightGreen => named("#16C60C"),
        Color::LightYellow => named("#F9F1A5"),
        Color::LightBlue => named("#3B78FF"),
        Color::LightMagenta => named("#B4009E"),
        Color::LightCyan => named("#61D6D6"),
        Color::White => named("#F2F2F2"),
        Color::Rgb(r, g, b) => format!("#{r:02X}{g:02X}{b:02X}"),
        Color::Indexed(i) => format!("hsl({} 40% 50%)", u32::from(i) * 7 % 360),
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (path, keys, out) = (PathBuf::from(&args[0]), &args[1], PathBuf::from(&args[2]));
    let cols = args.get(3).and_then(|v| v.parse().ok()).unwrap_or(130u16);
    let rows = args.get(4).and_then(|v| v.parse().ok()).unwrap_or(40u16);

    let mut app = App::new(Toolchain::detect(), Some(path));
    app.settle(Duration::from_secs(120));
    for c in keys.chars().filter(|&c| c != '_') {
        app.handle_key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE));
        app.settle(Duration::from_secs(120));
    }
    let mut terminal = Terminal::new(TestBackend::new(cols, rows)).unwrap();
    terminal.draw(|frame| app.draw(frame)).unwrap();
    let buffer = terminal.backend().buffer();

    let (bg0, fg0) = ("#0C0C0C", "#CCCCCC");
    let mut html = format!(
        "<!doctype html><meta charset=utf-8><body style='margin:0;background:{bg0}'>\
         <pre style='margin:0;padding:12px;font:15px/1.25 \"Cascadia Mono\",Consolas,monospace;color:{fg0}'>"
    );
    for y in 0..buffer.area.height {
        for x in 0..buffer.area.width {
            let cell = &buffer[(x, y)];
            let (mut fg, mut bg) = (css(cell.fg, fg0), css(cell.bg, "transparent"));
            if cell.modifier.contains(Modifier::REVERSED) {
                std::mem::swap(&mut fg, &mut bg);
                if fg == "transparent" {
                    fg = bg0.into();
                }
            }
            let weight = if cell.modifier.contains(Modifier::BOLD) {
                "bold"
            } else {
                "normal"
            };
            let style = if cell.modifier.contains(Modifier::ITALIC) {
                "italic"
            } else {
                "normal"
            };
            let deco = if cell.modifier.contains(Modifier::UNDERLINED) {
                "underline"
            } else {
                "none"
            };
            let dim = if cell.modifier.contains(Modifier::DIM) {
                "opacity:.6;"
            } else {
                ""
            };
            let symbol = cell.symbol().replace('&', "&amp;").replace('<', "&lt;");
            let _ = write!(
                html,
                "<span style='color:{fg};background:{bg};font-weight:{weight};font-style:{style};text-decoration:{deco};{dim}'>{symbol}</span>"
            );
        }
        html.push('\n');
    }
    html.push_str("</pre>");
    std::fs::write(out, html).unwrap();
}
