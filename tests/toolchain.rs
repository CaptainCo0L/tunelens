//! Tool provenance reported in every report.

#[test]
fn reported_lofty_version_matches_cargo_lock() {
    let lock = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/Cargo.lock")).unwrap();
    let locked = lock
        .split("[[package]]")
        .find(|p| p.contains("name = \"lofty\"\n"))
        .and_then(|p| p.lines().find_map(|l| l.strip_prefix("version = \"")))
        .map(|v| v.trim_end_matches('"'))
        .expect("lofty in Cargo.lock");
    assert_eq!(tunelens::toolchain::LOFTY_VERSION, locked);
}
