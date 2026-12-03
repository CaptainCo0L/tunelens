//! Tool provenance reported in every report.

#[test]
fn reported_lofty_version_matches_cargo_lock() {
    let lock =
        std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../Cargo.lock")).unwrap();
    // Compare whole lines: Git may check Cargo.lock out with CRLF endings on Windows.
    let locked = lock
        .split("[[package]]")
        .find(|p| p.lines().any(|l| l.trim() == r#"name = "lofty""#))
        .and_then(|p| {
            p.lines()
                .find_map(|l| l.trim().strip_prefix("version = \""))
        })
        .map(|v| v.trim_end_matches('"'))
        .expect("lofty in Cargo.lock");
    assert_eq!(tunelens::toolchain::LOFTY_VERSION, locked);
}

// Where FFmpeg is looked for. A GUI started from Explorer may not see a PATH that changed after
// login, so after PATH come the folders Windows package managers install into.

use std::collections::HashMap;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use tunelens::toolchain::Toolchain;

const EXE: &str = if cfg!(windows) { ".exe" } else { "" };

fn put_tools(dir: &Path) -> PathBuf {
    std::fs::create_dir_all(dir).unwrap();
    for name in ["ffmpeg", "ffprobe"] {
        std::fs::write(dir.join(format!("{name}{EXE}")), b"").unwrap();
    }
    dir.to_path_buf()
}

fn env(vars: &[(&str, &Path)]) -> impl Fn(&str) -> Option<OsString> {
    let vars: HashMap<String, OsString> = vars
        .iter()
        .map(|(k, v)| (k.to_string(), v.as_os_str().to_owned()))
        .collect();
    move |key| vars.get(key).cloned()
}

#[test]
fn tools_next_to_the_app_win_over_path() {
    let root = tempfile::tempdir().unwrap();
    let beside = put_tools(&root.path().join("app"));
    let on_path = put_tools(&root.path().join("path"));
    let found = Toolchain::detect_in(Some(&beside), env(&[("PATH", &on_path)]));
    assert_eq!(found.ffmpeg, Some(beside.join(format!("ffmpeg{EXE}"))));
    assert_eq!(found.ffprobe, Some(beside.join(format!("ffprobe{EXE}"))));
}

#[test]
fn a_winget_ffmpeg_is_found_when_path_lacks_it() {
    let root = tempfile::tempdir().unwrap();
    let local = root.path().join("Local");
    let bin = put_tools(
        &local.join(r"Microsoft/WinGet/Packages/Gyan.FFmpeg_Microsoft.Winget.Source_8wekyb3d8bbwe/ffmpeg-9.0-full_build/bin"),
    );
    let empty = root.path().join("empty");
    let found = Toolchain::detect_in(None, env(&[("PATH", &empty), ("LOCALAPPDATA", &local)]));
    assert_eq!(found.ffmpeg, Some(bin.join(format!("ffmpeg{EXE}"))));
}

#[test]
fn scoop_and_chocolatey_folders_are_searched() {
    let root = tempfile::tempdir().unwrap();
    let profile = root.path().join("user");
    let shims = put_tools(&profile.join("scoop/shims"));
    let found = Toolchain::detect_in(None, env(&[("USERPROFILE", &profile)]));
    assert_eq!(found.ffprobe, Some(shims.join(format!("ffprobe{EXE}"))));

    let data = root.path().join("ProgramData");
    let choco = put_tools(&data.join("chocolatey/bin"));
    let found = Toolchain::detect_in(None, env(&[("ProgramData", &data)]));
    assert_eq!(found.ffprobe, Some(choco.join(format!("ffprobe{EXE}"))));
}

#[test]
fn nothing_found_is_none() {
    let root = tempfile::tempdir().unwrap();
    let found = Toolchain::detect_in(Some(root.path()), env(&[("PATH", root.path())]));
    assert_eq!((found.ffmpeg, found.ffprobe), (None, None));
}
