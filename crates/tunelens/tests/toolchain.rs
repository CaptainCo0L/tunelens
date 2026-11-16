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
