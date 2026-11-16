//! Library throughput: one file at a time (like `--json`) vs the app's analyze-all, which
//! runs one worker per CPU core.  Usage: cargo run --release --example batch_bench -- DIR

use std::path::PathBuf;
use std::time::{Duration, Instant};

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use tunelens::library::scan;
use tunelens::report::build_report;
use tunelens::toolchain::Toolchain;
use tunelens_cli::app::App;

fn main() {
    let dir = PathBuf::from(std::env::args().nth(1).expect("DIR"));
    let files: Vec<PathBuf> = scan(&dir).collect();
    let toolchain = Toolchain::detect();
    toolchain.versions();

    let start = Instant::now();
    for file in &files {
        build_report(file, &toolchain, &Default::default(), None);
    }
    let sequential = start.elapsed();

    let mut app = App::new(Toolchain::detect(), Some(dir));
    app.settle(Duration::from_secs(600));
    let start = Instant::now();
    app.handle_key(KeyEvent::new(KeyCode::Char('r'), KeyModifiers::NONE));
    app.settle(Duration::from_secs(600));
    let parallel = start.elapsed();

    let cores = std::thread::available_parallelism().map_or(1, usize::from);
    println!("{} files, {cores} cores", files.len());
    println!("one at a time: {:.2} s", sequential.as_secs_f64());
    println!(
        "analyze-all:   {:.2} s  ({:.1}x)",
        parallel.as_secs_f64(),
        sequential.as_secs_f64() / parallel.as_secs_f64()
    );
}
