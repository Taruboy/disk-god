#[test]
fn tauri_conf_version_matches_cargo() {
    let conf: serde_json::Value =
        serde_json::from_str(include_str!("../tauri.conf.json")).unwrap();
    assert_eq!(conf["version"], env!("CARGO_PKG_VERSION"));
}
