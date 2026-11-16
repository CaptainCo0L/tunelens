//! tunelens [PATH]           open the TUI
//! tunelens --json PATH...   print reports as JSON (no UI)

use std::path::PathBuf;
use std::process::ExitCode;

use tunelens::export::{to_json, to_json_array};
use tunelens::library::scan;
use tunelens::report::build_report;
use tunelens::toolchain::Toolchain;

const USAGE: &str = "\
Usage: tunelens [PATH]           open the TUI on a file or library folder
       tunelens --json PATH...   print reports as JSON instead of opening the UI
       tunelens --version";

fn fail(message: &str) -> ExitCode {
    eprintln!("tunelens: error: {message}\n\n{USAGE}");
    ExitCode::from(2)
}

fn json(paths: &[PathBuf]) -> ExitCode {
    if paths.is_empty() {
        return fail("--json needs at least one PATH");
    }
    if let Some(missing) = paths.iter().find(|p| !p.exists()) {
        return fail(&format!("no such file or folder: {}", missing.display()));
    }
    let files: Vec<PathBuf> = paths.iter().flat_map(|p| scan(p)).collect();
    if files.is_empty() {
        return fail("no supported audio files found in the given PATHs");
    }
    let toolchain = Toolchain::detect();
    let reports: Vec<_> = files
        .iter()
        .map(|f| build_report(f, &toolchain, &Default::default(), None))
        .collect();
    // The shape depends only on the arguments, never on how many files a folder holds:
    // one file argument gives an object, anything else an array.
    let single_file = paths.len() == 1 && paths[0].is_file();
    println!(
        "{}",
        if single_file {
            to_json(&reports[0])
        } else {
            to_json_array(&reports)
        }
    );
    ExitCode::SUCCESS
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("--version" | "-V") => {
            println!("tunelens {}", env!("CARGO_PKG_VERSION"));
            ExitCode::SUCCESS
        }
        Some("--help" | "-h") => {
            println!("{USAGE}");
            ExitCode::SUCCESS
        }
        Some("--json") => json(&args[1..].iter().map(PathBuf::from).collect::<Vec<_>>()),
        Some(flag) if flag.starts_with('-') => fail(&format!("unknown option {flag}")),
        _ if args.len() > 1 => fail("the UI opens one PATH at a time"),
        path => match tunelens_cli::app::run(path.map(PathBuf::from)) {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("tunelens: {e}");
                ExitCode::FAILURE
            }
        },
    }
}
