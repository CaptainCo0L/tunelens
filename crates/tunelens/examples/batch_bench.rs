//! Library throughput: one file at a time (like `--json`) vs `batch::analyze_all`, which
//! runs one worker per CPU core.  Usage: cargo run --release -p tunelens --example batch_bench -- DIR

use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::time::Instant;

use tunelens::batch::analyze_all;
use tunelens::library::scan;
use tunelens::report::build_report;
use tunelens::toolchain::Toolchain;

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

    let start = Instant::now();
    analyze_all(
        files.clone(),
        &toolchain,
        &Default::default(),
        0,
        &AtomicBool::new(false),
        |_, _| {},
    );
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
