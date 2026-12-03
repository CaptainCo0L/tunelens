//! tunelens inspect PATH...   what each file is, its levels and what's notable
//! tunelens audit DIR         a whole library at a glance
//!
//! Exit codes: 0 done; 1 a file reached the `--fail-on` level; 2 bad arguments, a missing
//! path, or no supported audio found.

mod text;

use std::collections::HashMap;
use std::io::{IsTerminal, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::atomic::AtomicBool;

use clap::{Parser, Subcommand, ValueEnum};
use tunelens::batch::analyze_all;
use tunelens::export::{to_json, to_json_array};
use tunelens::library::scan;
use tunelens::measurement::MeasurementSettings;
use tunelens::present::{Verdict, format as f};
use tunelens::report::Report;
use tunelens::toolchain::Toolchain;

use text::Paint;

#[derive(Parser)]
#[command(
    name = "tunelens",
    version,
    about = "Inspect audio files and audit music libraries: what can be measured, what it may \
             indicate, and what cannot be known from the file alone."
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// What each file is, its levels and spectrum, and what's notable about it.
    Inspect {
        /// Audio files, or folders to look through.
        #[arg(required = true)]
        paths: Vec<PathBuf>,
        #[command(flatten)]
        output: OutputArgs,
    },
    /// A library at a glance: codecs, sample rates, observations, and the files that need
    /// attention. Analyzes on every core.
    Audit {
        /// The library folder.
        dir: PathBuf,
        #[command(flatten)]
        output: OutputArgs,
    },
}

#[derive(clap::Args)]
struct OutputArgs {
    /// Print reports as JSON instead. `inspect` prints one object for a single file
    /// argument and an array otherwise; `audit` always prints an array.
    #[arg(long)]
    json: bool,
    /// Exit with code 1 when any file reaches this level.
    #[arg(long, value_name = "LEVEL")]
    fail_on: Option<FailOn>,
    /// Colour the text output. `auto`: only on a terminal, and not when NO_COLOR is set.
    #[arg(long, value_name = "WHEN", default_value = "auto")]
    color: ColorChoice,
    /// Skip true peak (its 4x oversampling is about half the analysis time).
    /// Loudness is still measured.
    #[arg(long)]
    no_true_peak: bool,
}

#[derive(Clone, Copy, ValueEnum)]
enum ColorChoice {
    Auto,
    Always,
    Never,
}

#[derive(Clone, Copy, ValueEnum)]
enum FailOn {
    /// A warning or a problem.
    Warning,
    /// A problem: a stage that could not run.
    Problem,
}

impl FailOn {
    fn reached_by(self, report: &Report) -> bool {
        matches!(
            (self, Verdict::of(report)),
            (_, Verdict::Problems) | (FailOn::Warning, Verdict::Warnings)
        )
    }
}

fn error(message: &str) -> ExitCode {
    eprintln!("tunelens: error: {message}");
    ExitCode::from(2)
}

/// The supported audio files under `paths`, in the order given (folders in scan order).
fn files_in(paths: &[PathBuf]) -> Result<Vec<PathBuf>, ExitCode> {
    if let Some(missing) = paths.iter().find(|p| !p.exists()) {
        return Err(error(&format!(
            "no such file or folder: {}",
            missing.display()
        )));
    }
    let files: Vec<PathBuf> = paths.iter().flat_map(|p| scan(p)).collect();
    if files.is_empty() {
        return Err(error("no supported audio files found"));
    }
    Ok(files)
}

/// Analyze `files` on every core, returning reports in the files' order. With `progress`,
/// counts up on stderr as files finish.
fn analyze(files: &[PathBuf], output: &OutputArgs, progress: bool) -> Vec<Report> {
    let toolchain = Toolchain::detect();
    for (name, path) in [
        ("ffprobe", &toolchain.ffprobe),
        ("ffmpeg", &toolchain.ffmpeg),
    ] {
        if path.is_none() {
            eprintln!(
                "tunelens: {name} not found: reports will be incomplete. Install FFmpeg (on Windows: winget install Gyan.FFmpeg)."
            );
        }
    }
    let settings = MeasurementSettings {
        true_peak: !output.no_true_peak,
        ..Default::default()
    };
    let mut done: HashMap<PathBuf, Report> = HashMap::with_capacity(files.len());
    let total = files.len();
    analyze_all(
        files.to_vec(),
        &toolchain,
        &settings,
        0,
        &AtomicBool::new(false),
        |path, report| {
            done.insert(path, report);
            if progress {
                eprint!("\rAnalyzing… {} of {total}", done.len());
                let _ = std::io::stderr().flush();
            }
        },
    );
    if progress {
        eprint!("\r\x1b[2K");
    }
    files
        .iter()
        .map(|p| done.remove(p).expect("every file is reported"))
        .collect()
}

fn finish(reports: &[Report], fail_on: Option<FailOn>) -> ExitCode {
    match fail_on {
        Some(level) if reports.iter().any(|r| level.reached_by(r)) => ExitCode::from(1),
        _ => ExitCode::SUCCESS,
    }
}

fn paint(choice: ColorChoice) -> Paint {
    Paint {
        colour: match choice {
            ColorChoice::Always => true,
            ColorChoice::Never => false,
            ColorChoice::Auto => {
                std::io::stdout().is_terminal() && std::env::var_os("NO_COLOR").is_none()
            }
        },
    }
}

fn inspect(paths: &[PathBuf], output: &OutputArgs) -> ExitCode {
    let files = match files_in(paths) {
        Ok(files) => files,
        Err(code) => return code,
    };
    let reports = analyze(&files, output, false);
    if output.json {
        // The shape depends only on the arguments, never on how many files a folder holds.
        let single_file = paths.len() == 1 && paths[0].is_file();
        println!(
            "{}",
            if single_file {
                to_json(&reports[0])
            } else {
                to_json_array(&reports)
            }
        );
    } else {
        let paint = paint(output.color);
        let pages: Vec<String> = reports.iter().map(|r| text::report(r, paint)).collect();
        print!("{}", pages.join("\n"));
    }
    finish(&reports, output.fail_on)
}

fn audit(dir: &Path, output: &OutputArgs) -> ExitCode {
    let files = match files_in(&[dir.to_path_buf()]) {
        Ok(files) => files,
        Err(code) => return code,
    };
    let reports = analyze(&files, output, std::io::stderr().is_terminal());
    if output.json {
        println!("{}", to_json_array(&reports));
    } else {
        let named: Vec<(String, &Report)> = files
            .iter()
            .zip(&reports)
            .map(|(path, r)| {
                let name = path.strip_prefix(dir).unwrap_or(path);
                (f::clean(&name.display().to_string()), r)
            })
            .collect();
        print!("{}", text::audit(files.len(), &named, paint(output.color)));
    }
    finish(&reports, output.fail_on)
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    match &cli.command {
        Command::Inspect { paths, output } => inspect(paths, output),
        Command::Audit { dir, output } => audit(dir, output),
    }
}
