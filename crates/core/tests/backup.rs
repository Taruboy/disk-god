//! Everything lives under a tempdir: originals, backups root, fake install dirs and fake uninstallers.
use disk_god_core::attribution::inventory::{AppKind, InstalledApp, Inventory};
use disk_god_core::attribution::*;
use disk_god_core::backup::*;
use disk_god_core::scan::*;
use disk_god_core::uninstall::*;
use std::fs;
use std::os::windows::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::AtomicBool;
use std::time::SystemTime;

fn put(root: &Path, rel: &str, size: usize) {
    let p = root.join(rel);
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    fs::write(p, vec![7u8; size]).unwrap();
}

fn vol() -> tempfile::TempDir {
    let d = tempfile::tempdir().unwrap();
    fs::create_dir_all(d.path().join(r"Users\u")).unwrap();
    d
}

fn foo(install: PathBuf) -> InstalledApp {
    InstalledApp {
        name: "Foo".into(),
        publisher: None,
        kind: AppKind::Game,
        source: "Steam 설치 정보",
        install_path: Some(install),
        last_played: None,
        steam_appid: None,
        playtime_min: None,
        uninstall: None,
        uninstall_key: None,
        version: None,
    }
}

fn setup(root: &Path, install_rel: &str) -> (Scan, Attribution) {
    let s = scan(root, &|_| {}).unwrap();
    let inv = Inventory { apps: vec![foo(root.join(install_rel))], warnings: vec![] };
    let a = attribute(&s, &inv, &Context::for_volume(root));
    (s, a)
}

fn owner<'a>(a: &'a Attribution, name: &str) -> &'a Owner {
    a.owners.iter().find(|o| o.name == name).unwrap()
}

fn fake(dir: &Path, body: &str) -> UninstallMethod {
    let bat = dir.join("fake-uninstall.bat");
    fs::write(&bat, format!("@echo off\r\n{body}\r\n")).unwrap();
    UninstallMethod::Command(UninstallCommand { exe: bat, args: String::new(), stripped: vec![] })
}

fn files_under(p: &Path) -> Vec<String> {
    let mut v = vec![];
    fn go(p: &Path, base: &Path, v: &mut Vec<String>) {
        for e in fs::read_dir(p).unwrap().flatten() {
            if e.path().is_dir() {
                go(&e.path(), base, v);
            } else {
                v.push(e.path().strip_prefix(base).unwrap().to_string_lossy().to_lowercase());
            }
        }
    }
    go(p, p, &mut v);
    v.sort();
    v
}

fn saved_game(d: &Path) {
    put(d, r"Games\Foo\Saved\Config\a.ini", 1000);
    put(d, r"Games\Foo\Saved\Logs\l.log", 1000);
    put(d, r"Games\Foo\Saved\x.dmp", 1000);
    put(d, r"Games\Foo\main.pak", 1000);
}

#[test]
fn backs_up_user_data_without_logs() {
    let d = vol();
    saved_game(d.path());
    let (s, a) = setup(d.path(), r"Games\Foo");
    let o = owner(&a, "Foo");
    let root = d.path().join("backups");
    let p = preview(&s, &a, o, &root, SystemTime::now());
    assert_eq!(p.candidates.len(), 1, "Config only; Logs and the .dmp go to excluded");
    assert_eq!(p.candidates[0].bytes, 1000, "only a.ini is copied; Logs and .dmp are not part of the size");
    assert!(p.dest.starts_with(root.join("Foo")));
    let m = bk(&p, o, install_dir(&s, o).as_deref(), "0.5.1");
    assert_eq!(m.entries.len(), 1);
    assert_eq!((m.entries[0].files, m.entries[0].bytes), (1, 1000));
    assert_eq!(files_under(&p.dest.join(&m.entries[0].dir)), ["a.ini"]);
    assert!(p.dest.join("manifest.json").is_file());
}

#[test]
fn backup_failure_blocks_uninstall() {
    let d = vol();
    saved_game(d.path());
    let (s, a) = setup(d.path(), r"Games\Foo");
    let o = owner(&a, "Foo");
    let p = preview(&s, &a, o, &d.path().join("backups"), SystemTime::now());
    let marker = d.path().join("ran.txt");
    let m = fake(d.path(), &format!("echo x> \"{}\"", marker.display()));
    let _held = fs::OpenOptions::new().read(true).share_mode(0).open(d.path().join(r"Games\Foo\Saved\Config\a.ini")).unwrap();
    let f = backup_then_uninstall(&p, &all(&p), o, None, &m, "0.5.1", &AtomicBool::new(false), &|| {}).unwrap();
    assert!(matches!(f, Flow::BackupFailed(BackupError::Copy { .. })), "{f:?}");
    assert!(!marker.exists());
    assert!(!p.dest.join("manifest.json").exists());
}

#[test]
fn no_user_data_still_runs_uninstall() {
    let d = vol();
    put(d.path(), r"Games\Foo\main.pak", 1000);
    let (s, a) = setup(d.path(), r"Games\Foo");
    let o = owner(&a, "Foo");
    let p = preview(&s, &a, o, &d.path().join("backups"), SystemTime::now());
    assert!(p.candidates.is_empty());
    let marker = d.path().join("ran.txt");
    let m = fake(d.path(), &format!("echo x> \"{}\"", marker.display()));
    let f = backup_then_uninstall(&p, &all(&p), o, None, &m, "0.5.1", &AtomicBool::new(false), &|| {}).unwrap();
    assert!(matches!(f, Flow::Ran { manifest: None, outcome: RunOutcome::Exited(0) }), "{f:?}");
    assert!(marker.exists());
}

#[test]
fn junction_in_user_data_not_followed() {
    let d = vol();
    saved_game(d.path());
    put(d.path(), r"Elsewhere\outside.txt", 500);
    let out = Command::new("cmd")
        .args(["/c", "mklink", "/J"])
        .arg(d.path().join(r"Games\Foo\Saved\Link"))
        .arg(d.path().join("Elsewhere"))
        .output()
        .unwrap();
    assert!(out.status.success());
    let (s, a) = setup(d.path(), r"Games\Foo");
    let o = owner(&a, "Foo");
    let p = preview(&s, &a, o, &d.path().join("backups"), SystemTime::now());
    let m = bk(&p, o, None, "0.5.1");
    assert_eq!(files_under(&p.dest.join(&m.entries[0].dir)), ["a.ini"]);
}

#[test]
fn manifest_round_trip() {
    let d = vol();
    saved_game(d.path());
    let (s, a) = setup(d.path(), r"Games\Foo");
    let o = owner(&a, "Foo");
    let root = d.path().join("backups");
    let p = preview(&s, &a, o, &root, SystemTime::now());
    let m = bk(&p, o, install_dir(&s, o).as_deref(), "0.5.1");
    let v = list(&root);
    assert_eq!(v.len(), 1);
    match &v[0] {
        Listed::Ok { path, manifest, bytes } => {
            assert_eq!(path, &p.dest);
            assert_eq!(manifest.owner_key, m.owner_key);
            assert_eq!(manifest.owner_name, "Foo");
            assert_eq!(manifest.install_dir, Some(d.path().join(r"Games\Foo")));
            assert_eq!(manifest.entries[0].original, d.path().join(r"Games\Foo\Saved\Config"));
            assert_eq!(*bytes, 1000);
        }
        x => panic!("{x:?}"),
    }
    let j: serde_json::Value = serde_json::from_str(&fs::read_to_string(p.dest.join("manifest.json")).unwrap()).unwrap();
    assert_eq!(j["version"], 2);
    assert_eq!(j["owner"]["name"], "Foo");
    assert_eq!(j["entries"][0]["dir"], "1");
}

#[test]
fn broken_manifest_listed_unrestorable() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().join("backups");
    fs::create_dir_all(root.join(r"Foo\2026-01-01_1000")).unwrap();
    fs::write(root.join(r"Foo\2026-01-01_1000\manifest.json"), "{ nope").unwrap();
    fs::create_dir_all(root.join(r"Foo\2026-01-02_1000")).unwrap();
    fs::create_dir_all(root.join(r"Bar\2026-01-03_1000")).unwrap();
    fs::write(
        root.join(r"Bar\2026-01-03_1000\manifest.json"),
        r#"{"version":3,"owner":{"name":"Bar","key":"k"},"install_dir":null,"created_at":"x","app_version":"1","entries":[]}"#,
    )
    .unwrap();
    let v = list(&root);
    assert_eq!(v.len(), 3);
    assert!(v.iter().all(|l| matches!(l, Listed::Broken { .. })));
}

fn manifest(key: &str, install: Option<PathBuf>, original: PathBuf) -> Manifest {
    Manifest {
        version: 1,
        owner_name: "Foo".into(),
        owner_key: key.into(),
        install_dir: install,
        created_at: "x".into(),
        app_version: "0.5.1".into(),
        entries: vec![BackupEntry { dir: "1".into(), original, kind: EntryKind::Dir, files: 2, bytes: 2 }],
    }
}

#[test]
fn restore_counts_overwrites() {
    let d = vol();
    put(d.path(), r"Games\Foo\main.pak", 10);
    put(d.path(), r"Games\Foo\Saved\Config\a.ini", 5);
    let (s, a) = setup(d.path(), r"Games\Foo");
    let o = owner(&a, "Foo");
    let bk = d.path().join(r"bk\1");
    put(&bk, r"Config\a.ini", 1);
    put(&bk, r"Config\b.ini", 1);
    let m = manifest(&o.key, Some(d.path().join(r"Games\Foo")), d.path().join(r"Games\Foo\Saved"));
    let plan = restore_plan(&m, &d.path().join("bk"), &s, &a, false);
    assert_eq!(plan.blocked, None);
    assert_eq!(plan.overwrite_files, 1);
    assert_eq!(restore(&plan).unwrap(), 2);
    assert_eq!(fs::metadata(d.path().join(r"Games\Foo\Saved\Config\a.ini")).unwrap().len(), 1);
    assert!(d.path().join(r"Games\Foo\Saved\Config\b.ini").is_file());
}

#[test]
fn restore_remaps_moved_install_dir() {
    let d = vol();
    put(d.path(), r"Moved\Foo\main.pak", 10);
    let (s, a) = setup(d.path(), r"Moved\Foo");
    let o = owner(&a, "Foo");
    let bk = d.path().join(r"bk\1");
    put(&bk, r"Config\a.ini", 1);
    let m = manifest(&o.key, Some(d.path().join(r"Old\Foo")), d.path().join(r"Old\Foo\Saved"));
    let plan = restore_plan(&m, &d.path().join("bk"), &s, &a, false);
    assert_eq!(plan.targets, vec![(bk, d.path().join(r"Moved\Foo\Saved"))]);
    assert_eq!(plan.overwrite_files, 0);
}

#[test]
fn restore_blocked_when_not_installed() {
    let d = vol();
    put(d.path(), r"Games\Foo\main.pak", 10);
    let (s, a) = setup(d.path(), r"Games\Foo");
    let m = manifest("no-such-key", None, d.path().join("x"));
    let plan = restore_plan(&m, &d.path().join("bk"), &s, &a, false);
    assert_eq!(plan.blocked, Some("먼저 다시 설치하고 다시 스캔하세요"));
    assert!(restore(&plan).is_err());
}

#[test]
fn restore_blocked_when_elevated() {
    let d = vol();
    put(d.path(), r"Games\Foo\main.pak", 10);
    let (s, a) = setup(d.path(), r"Games\Foo");
    let o = owner(&a, "Foo");
    let m = manifest("no-such-key", None, d.path().join("x"));
    let plan = restore_plan(&m, &d.path().join("bk"), &s, &a, true);
    assert_eq!(plan.blocked, Some("관리자 모드에서는 복원할 수 없습니다 (파일 소유자가 바뀝니다)"));
    let m = manifest(&o.key, None, d.path().join("x"));
    assert!(restore_plan(&m, &d.path().join("bk"), &s, &a, true).blocked.is_some());
}

#[test]
fn junction_root_not_in_sources() {
    let d = vol();
    put(d.path(), r"Games\Foo\main.pak", 1000);
    put(d.path(), r"Elsewhere\Saved\a.ini", 500);
    let out = Command::new("cmd").args(["/c", "mklink", "/J"]).arg(d.path().join(r"Games\Foo\Saved")).arg(d.path().join(r"Elsewhere\Saved")).output().unwrap();
    assert!(out.status.success());
    let (s, a) = setup(d.path(), r"Games\Foo");
    let o = owner(&a, "Foo");
    let p = preview(&s, &a, o, &d.path().join("backups"), SystemTime::now());
    assert!(p.candidates.is_empty(), "{:?}", p.candidates);
}

#[test]
fn unreadable_manifest_fields_are_broken() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().join("backups");
    for (i, (dir, orig)) in [(r"..\x", r"C:\a"), ("1", "rel\\path")].iter().enumerate() {
        let p = root.join(format!(r"Foo\2026-01-0{}_1000", i + 1));
        fs::create_dir_all(&p).unwrap();
        let j = serde_json::json!({"version":1,"owner":{"name":"Foo","key":"k"},"install_dir":null,"created_at":"x","app_version":"1",
            "entries":[{"dir":dir,"original":orig,"files":0,"bytes":0}]});
        fs::write(p.join("manifest.json"), j.to_string()).unwrap();
    }
    let v = list(&root);
    assert_eq!(v.len(), 2);
    assert!(v.iter().all(|l| matches!(l, Listed::Broken { .. })), "{v:?}");
}

#[test]
fn restore_blocked_when_backup_subfolder_missing() {
    let d = vol();
    put(d.path(), r"Games\Foo\main.pak", 10);
    let (s, a) = setup(d.path(), r"Games\Foo");
    let o = owner(&a, "Foo");
    fs::create_dir_all(d.path().join("bk")).unwrap();
    let m = manifest(&o.key, None, d.path().join("x"));
    let plan = restore_plan(&m, &d.path().join("bk"), &s, &a, false);
    assert!(plan.blocked.is_some());
    assert!(restore(&plan).is_err());
}

#[test]
fn restore_blocked_when_install_dir_unknown_now() {
    let d = vol();
    put(d.path(), r"Games\Foo\main.pak", 10);
    let (s, mut a) = setup(d.path(), r"Games\Foo");
    let key = owner(&a, "Foo").key.clone();
    // The owner is still known but has no install folder in this scan.
    a.owners.iter_mut().find(|o| o.key == key).unwrap().locations.clear();
    assert!(install_dir(&s, owner(&a, "Foo")).is_none());
    fs::create_dir_all(d.path().join(r"bk\1")).unwrap();
    let m = manifest(&key, Some(d.path().join(r"Old\Foo")), d.path().join(r"Old\Foo\Saved"));
    let plan = restore_plan(&m, &d.path().join("bk"), &s, &a, false);
    assert_eq!(plan.blocked, Some("먼저 다시 설치하고 다시 스캔하세요"));
}

#[test]
fn excluded_file_root_does_not_block_backup() {
    let d = vol();
    put(d.path(), r"Games\Foo\main.pak", 10);
    put(d.path(), r"Games\Foo\game.log", 7);
    put(d.path(), r"Games\Foo\Saved\Config\a.ini", 7);
    let (s, a) = setup(d.path(), r"Games\Foo");
    let o = owner(&a, "Foo");
    let p = BackupPreview {
        candidates: vec![cand(1, d.path().join(r"Games\Foo\game.log"), CandKind::File), cand(2, d.path().join(r"Games\Foo\Saved"), CandKind::Dir)],
        excluded: vec![],
        dest: d.path().join(r"backups\Foo\2026-01-01_1000"),
    };
    let m = bk(&p, o, install_dir(&s, o).as_deref(), "0.5.1");
    assert_eq!(m.entries.len(), 1);
    assert_eq!(files_under(&p.dest.join(&m.entries[0].dir)), [r"config\a.ini"]);
}

#[test]
fn single_file_root_backup_and_restore() {
    let d = vol();
    put(d.path(), r"Games\Foo\main.pak", 10);
    put(d.path(), r"Games\Foo\settings.ini", 7);
    let (s, a) = setup(d.path(), r"Games\Foo");
    let o = owner(&a, "Foo");
    let p = BackupPreview { candidates: vec![cand(1, d.path().join(r"Games\Foo\settings.ini"), CandKind::File)], excluded: vec![], dest: d.path().join(r"backups\Foo\2026-01-01_1000") };
    let m = bk(&p, o, install_dir(&s, o).as_deref(), "0.5.1");
    assert_eq!(m.entries[0].original, d.path().join(r"Games\Foo\settings.ini"));
    assert_eq!(m.entries[0].kind, EntryKind::File);
    assert_eq!(files_under(&p.dest.join("1")), ["settings.ini"]);
    fs::write(d.path().join(r"Games\Foo\settings.ini"), b"changed!!").unwrap();
    let plan = restore_plan(&m, &p.dest, &s, &a, false);
    assert_eq!(plan.overwrite_files, 1);
    assert_eq!(restore(&plan).unwrap(), 1);
    assert_eq!(fs::metadata(d.path().join(r"Games\Foo\settings.ini")).unwrap().len(), 7);
}

#[test]
fn existing_dest_is_refused() {
    let d = vol();
    saved_game(d.path());
    let (s, a) = setup(d.path(), r"Games\Foo");
    let o = owner(&a, "Foo");
    let p = preview(&s, &a, o, &d.path().join("backups"), SystemTime::now());
    fs::create_dir_all(&p.dest).unwrap();
    assert!(matches!(run_backup(&p, &all(&p), o, None, "0.5.1"), Err(BackupError::Io(_))));
}

#[test]
fn all_excluded_root_not_in_preview() {
    let d = vol();
    put(d.path(), r"Games\Foo\main.pak", 1000);
    put(d.path(), r"Games\Foo\Saved\Logs\l.log", 1000);
    put(d.path(), r"Games\Foo\Saved\x.dmp", 1000);
    let (s, a) = setup(d.path(), r"Games\Foo");
    let o = owner(&a, "Foo");
    let p = preview(&s, &a, o, &d.path().join("backups"), SystemTime::now());
    assert!(p.candidates.is_empty(), "{:?}", p.candidates);
    assert!(p.excluded.iter().any(|e| e.0.eq_ignore_ascii_case("logs") && e.1 == 1000), "{:?}", p.excluded);
}

#[test]
fn backup_of_nothing_is_refused() {
    let d = vol();
    put(d.path(), r"Games\Foo\main.pak", 10);
    put(d.path(), r"Games\Foo\game.log", 7);
    let (_s, a) = setup(d.path(), r"Games\Foo");
    let o = owner(&a, "Foo");
    let p = BackupPreview { candidates: vec![cand(1, d.path().join(r"Games\Foo\game.log"), CandKind::File)], excluded: vec![], dest: d.path().join(r"backups\Foo\2026-01-01_1000") };
    assert!(matches!(run_backup(&p, &all(&p), o, None, "0.5.1"), Err(BackupError::Io(_))));
    assert!(!p.dest.exists());
}

#[test]
fn restore_reports_files_missing_from_backup() {
    let d = vol();
    put(d.path(), r"Games\Foo\main.pak", 10);
    let (s, a) = setup(d.path(), r"Games\Foo");
    let o = owner(&a, "Foo");
    put(&d.path().join(r"bk\1"), r"Config\a.ini", 1); // the manifest says 2 files
    let m = manifest(&o.key, Some(d.path().join(r"Games\Foo")), d.path().join(r"Games\Foo\Saved"));
    let plan = restore_plan(&m, &d.path().join("bk"), &s, &a, false);
    assert_eq!(plan.expected_files, 2);
    let (done, failures) = restore(&plan).unwrap_err();
    assert_eq!(done, 1);
    assert_eq!(failures.len(), 1);
    assert!(failures[0].1.contains('2'), "{failures:?}");
}

fn app_named(name: &str, install: PathBuf) -> InstalledApp {
    InstalledApp { name: name.into(), ..foo(install) }
}

fn setup_app(root: &Path, name: &str, install_rel: &str) -> (Scan, Attribution) {
    let s = scan(root, &|_| {}).unwrap();
    let inv = Inventory { apps: vec![app_named(name, root.join(install_rel))], warnings: vec![] };
    let a = attribute(&s, &inv, &Context::for_volume(root));
    (s, a)
}

fn cand(id: u32, path: PathBuf, kind: CandKind) -> BackupCandidate {
    BackupCandidate { id, path, kind, bytes: 7, checked: true, reason: None }
}

fn rel_sources(d: &Path, p: &BackupPreview) -> Vec<String> {
    let mut v: Vec<String> = p.candidates.iter().map(|s| s.path.strip_prefix(d).unwrap().to_string_lossy().to_lowercase()).collect();
    v.sort();
    v
}

#[test]
fn obs_shape_backs_up_roaming_not_deep_install_settings() {
    let d = vol();
    put(d.path(), r"Program Files\obs-studio\bin\obs.exe", 1000);
    put(d.path(), r"Program Files\obs-studio\data\obs-studio\themes\Light\settings\a.svg", 100);
    put(d.path(), r"Users\u\AppData\Roaming\obs-studio\basic\scenes\x.json", 200);
    put(d.path(), r"Users\u\AppData\Roaming\obs-studio\logs\l.txt", 300);
    let (s, a) = setup_app(d.path(), "obs-studio", r"Program Files\obs-studio");
    let o = owner(&a, "obs-studio");
    let p = preview(&s, &a, o, &d.path().join("backups"), SystemTime::now());
    assert_eq!(rel_sources(d.path(), &p), [r"users\u\appdata\roaming\obs-studio\basic"]);
    assert_eq!(p.candidates[0].bytes, 200, "logs are excluded, themes are not included");
    let m = bk(&p, o, None, "0.5.1");
    assert_eq!(files_under(&p.dest.join(&m.entries[0].dir)), [r"scenes\x.json"]);
}

#[test]
fn install_dir_config_at_depth_one_still_backed_up() {
    let d = vol();
    put(d.path(), r"Riot Games\League of Legends\Game\lol.exe", 1000);
    put(d.path(), r"Riot Games\League of Legends\Config\game.cfg", 50);
    put(d.path(), r"Riot Games\League of Legends\Game\Data\Deep\Settings\x.bin", 70);
    let (s, a) = setup_app(d.path(), "Foo", r"Riot Games\League of Legends");
    let o = owner(&a, "Foo");
    let p = preview(&s, &a, o, &d.path().join("backups"), SystemTime::now());
    assert_eq!(rel_sources(d.path(), &p), [r"riot games\league of legends\config\game.cfg"]);
}

struct Deny(PathBuf);
impl Deny {
    fn new(p: &Path) -> Deny {
        let user = std::env::var("USERNAME").unwrap();
        let g = Deny(p.to_path_buf()); // armed before the ACL changes so a panic still restores it
        let st = Command::new("icacls").arg(p).arg("/deny").arg(format!("{user}:(OI)(CI)(W,AD,WD)")).output().unwrap();
        assert!(st.status.success(), "{}", String::from_utf8_lossy(&st.stdout));
        g
    }
}
impl Drop for Deny {
    fn drop(&mut self) {
        let user = std::env::var("USERNAME").unwrap_or_default();
        let _ = Command::new("icacls").arg(&self.0).arg("/remove:d").arg(user).output();
    }
}

#[test]
fn restore_plan_excludes_unwritable_targets() {
    let d = vol();
    put(d.path(), r"Games\Foo\main.pak", 10);
    put(d.path(), r"Games\Foo\Saved\Config\a.ini", 5);
    fs::create_dir_all(d.path().join("Locked")).unwrap();
    let (s, a) = setup(d.path(), r"Games\Foo");
    let o = owner(&a, "Foo");
    put(&d.path().join(r"bk\1"), r"Config\a.ini", 1);
    put(&d.path().join(r"bk\2"), r"x.svg", 1);
    let ent = |dir: &str, original: PathBuf| BackupEntry { dir: dir.into(), original, kind: EntryKind::Dir, files: 1, bytes: 1 };
    let mut m = manifest(&o.key, None, PathBuf::new());
    let locked = d.path().join(r"Locked\deep\settings"); // does not exist: the nearest existing ancestor is probed
    m.entries = vec![ent("1", d.path().join(r"Games\Foo\Saved")), ent("2", locked.clone())];
    let _g = Deny::new(&d.path().join("Locked"));
    assert!(fs::File::create(d.path().join(r"Locked\probe.tmp")).is_err(), "deny ACL must really block writes");
    let plan = restore_plan(&m, &d.path().join("bk"), &s, &a, false);
    assert_eq!(plan.blocked, None);
    assert_eq!(plan.unwritable, vec![locked.clone()]);
    assert_eq!(plan.targets.len(), 1);
    assert_eq!(plan.expected_files, 1);
    assert_eq!(plan.overwrite_files, 1);
    assert_eq!(restore(&plan).unwrap(), 1);
    assert!(!locked.exists());
    // every entry unwritable -> blocked
    m.entries = vec![ent("2", locked.clone())];
    let plan = restore_plan(&m, &d.path().join("bk"), &s, &a, false);
    assert_eq!(plan.unwritable, vec![locked]);
    assert!(plan.blocked.is_some());
    assert!(restore(&plan).is_err());
}

#[test]
fn install_dir_depth_boundary() {
    let d = vol();
    put(d.path(), r"Games\Foo\main.pak", 1000);
    put(d.path(), r"Games\Foo\A\Saved\a.ini", 10);
    put(d.path(), r"Games\Foo\A\B\Saved\b.ini", 10);
    let (s, a) = setup(d.path(), r"Games\Foo");
    let o = owner(&a, "Foo");
    let p = preview(&s, &a, o, &d.path().join("backups"), SystemTime::now());
    assert_eq!(rel_sources(d.path(), &p), [r"games\foo\a\saved\a.ini"]);
}

#[test]
fn roaming_install_dir_not_backed_up_whole() {
    let d = vol();
    put(d.path(), r"Users\u\AppData\Roaming\Xapp\bin\xapp.exe", 1000);
    put(d.path(), r"Users\u\AppData\Roaming\Xapp\bin\Config\c.ini", 10);
    put(d.path(), r"Users\u\AppData\Roaming\Xapp\Settings\s.ini", 20);
    let (s, a) = setup_app(d.path(), "Xapp", r"Users\u\AppData\Roaming\Xapp\bin");
    let o = owner(&a, "Xapp");
    let p = preview(&s, &a, o, &d.path().join("backups"), SystemTime::now());
    let src = rel_sources(d.path(), &p);
    assert!(!src.iter().any(|x| x == r"users\u\appdata\roaming\xapp" || x.ends_with(r"\bin")), "{src:?}");
    assert!(src.iter().all(|x| src.iter().all(|y| x == y || !x.starts_with(&format!(r"{y}\")))), "overlap: {src:?}");
    let m = bk(&p, o, None, "0.5.1");
    let all: Vec<String> = m.entries.iter().flat_map(|e| files_under(&p.dest.join(&e.dir))).collect();
    assert!(!all.iter().any(|f| f.ends_with("xapp.exe")), "{all:?}");
}

#[test]
fn vendor_whole_folder_skips_nested_install_dir() {
    let d = vol();
    put(d.path(), r"Users\u\AppData\Roaming\Acme\Prod\bin\prod.exe", 1000);
    put(d.path(), r"Users\u\AppData\Roaming\Acme\Prod\Settings\s.ini", 20);
    put(d.path(), r"Users\u\AppData\Roaming\Acme\Other\o.ini", 5);
    let mk = |name: &str, install: PathBuf| InstalledApp { publisher: Some("Acme".into()), kind: AppKind::Program, ..app_named(name, install) };
    let s = scan(d.path(), &|_| {}).unwrap();
    let inv = Inventory { apps: vec![mk("Prod", d.path().join(r"Users\u\AppData\Roaming\Acme\Prod\bin")), mk("Other", d.path().join(r"Program Files\Other"))], warnings: vec![] };
    let a = attribute(&s, &inv, &Context::for_volume(d.path()));
    let o = owner(&a, "Prod");
    assert!(o.locations.iter().any(|l| l.backup_whole), "setup should hit the whole-folder link");
    let p = preview(&s, &a, o, &d.path().join("backups"), SystemTime::now());
    let src = rel_sources(d.path(), &p);
    assert!(!src.iter().any(|x| x.ends_with(r"\bin")), "{src:?}");
    assert!(src.iter().any(|x| x.contains(r"prod\settings")), "{src:?}");
}

// ---- v0.5.2: backup candidates ----

const BROWSER: &str = "앱 안 브라우저 데이터 — 보통 로그인하면 다시 받음";
const BIG: &str = "큰 폴더 — 필요하면 체크";
const MB: u64 = 1024 * 1024;

/// A sparse file of `bytes` (metadata length is what the backup counts).
fn put_big(root: &Path, rel: &str, bytes: u64) {
    let p = root.join(rel);
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    fs::File::create(p).unwrap().set_len(bytes).unwrap();
}

fn by_name<'a>(p: &'a BackupPreview, name: &str) -> &'a BackupCandidate {
    p.candidates.iter().find(|c| c.path.file_name().is_some_and(|n| n.eq_ignore_ascii_case(name))).unwrap_or_else(|| panic!("{name} in {:?}", p.candidates))
}

fn prev(d: &Path, name: &str, install_rel: &str) -> (Scan, Attribution, BackupPreview) {
    let (s, a) = setup_app(d, name, install_rel);
    let p = preview(&s, &a, owner(&a, name), &d.join("backups"), SystemTime::now());
    (s, a, p)
}

#[test]
fn browser_dirs_unchecked_with_reason() {
    let d = vol();
    put(d.path(), r"Program Files\Notion\Notion.exe", 1000);
    put_big(d.path(), r"Users\u\AppData\Roaming\Notion\Partitions\p1\data.bin", 300 * MB);
    put(d.path(), r"Users\u\AppData\Roaming\Notion\settings.json", 100);
    let (_, _, p) = prev(d.path(), "Notion", r"Program Files\Notion");
    assert_eq!(p.candidates.len(), 2, "{:?}", p.candidates);
    let b = by_name(&p, "Partitions");
    assert!(!b.checked);
    assert_eq!(b.reason, Some(BROWSER));
    assert_eq!(b.bytes, 300 * MB);
    let f = by_name(&p, "settings.json");
    assert!(f.checked && f.reason.is_none());
    assert_eq!(f.kind, CandKind::File);
}

#[test]
fn big_folder_unchecked() {
    let d = vol();
    put(d.path(), r"Program Files\Dawn\Dawn.exe", 1000);
    put_big(d.path(), r"Users\u\AppData\Roaming\Dawn\hosted-servers\s.bin", 250 * MB);
    put_big(d.path(), r"Users\u\AppData\Roaming\Dawn\profiles\p.json", 10 * MB);
    put(d.path(), r"Users\u\AppData\Roaming\Dawn\cache\c.bin", 5);
    let (_, _, p) = prev(d.path(), "Dawn", r"Program Files\Dawn");
    assert_eq!(p.candidates.len(), 2, "{:?}", p.candidates);
    let big = by_name(&p, "hosted-servers");
    assert!(!big.checked);
    assert_eq!(big.reason, Some(BIG));
    let small = by_name(&p, "profiles");
    assert!(small.checked && small.reason.is_none());
    assert_eq!(small.bytes, 10 * MB);
    assert_eq!(p.excluded, [("cache".to_string(), 5)]);
}

#[test]
fn over_50_groups_small_items_checked() {
    let d = vol();
    put(d.path(), r"Program Files\Zephyr\Zephyr.exe", 1000);
    for i in 0..60 {
        put(d.path(), &format!(r"Users\u\AppData\Roaming\Zephyr\f{i:02}.cfg"), 10);
    }
    put_big(d.path(), r"Users\u\AppData\Roaming\Zephyr\big\b.bin", 250 * MB);
    let (_, _, p) = prev(d.path(), "Zephyr", r"Program Files\Zephyr");
    assert_eq!(p.candidates.len(), 2, "{:?}", p.candidates);
    assert!(!p.candidates[0].checked && p.candidates[0].reason == Some(BIG));
    let g = &p.candidates[1];
    assert!(g.checked && g.reason.is_none());
    assert!(matches!(&g.kind, CandKind::Group(m) if m.len() == 60), "{:?}", g.kind);
    assert_eq!(g.bytes, 600);
    assert_eq!(g.path, d.path().join(r"Users\u\AppData\Roaming\Zephyr"));
    assert_ne!(p.candidates[0].id, p.candidates[1].id);
}

#[test]
fn bytes_exclude_deep_cache_and_browser() {
    let d = vol();
    put(d.path(), r"Program Files\Quokka\Quokka.exe", 1000);
    let r = r"Users\u\AppData\Roaming\Quokka";
    put(d.path(), &format!(r"{r}\data\keep.bin"), 100);
    put(d.path(), &format!(r"{r}\data\Cache\c.bin"), 40);
    put(d.path(), &format!(r"{r}\data\Network\n.bin"), 50);
    put(d.path(), &format!(r"{r}\data\sub\logs\l.txt"), 30);
    put(d.path(), &format!(r"{r}\Partitions\x\keep.bin"), 11);
    put(d.path(), &format!(r"{r}\Partitions\x\Network\n.bin"), 13);
    put(d.path(), &format!(r"{r}\Partitions\x\Cache\c.bin"), 7);
    let (s, a, p) = prev(d.path(), "Quokka", r"Program Files\Quokka");
    let data = by_name(&p, "data");
    assert_eq!(data.bytes, 100, "browser, cache and log names are not counted inside a normal folder");
    assert!(data.checked);
    let part = by_name(&p, "Partitions");
    assert_eq!(part.bytes, 24, "a browser candidate keeps its inner browser names; only cache is dropped");
    let ex = |n: &str| p.excluded.iter().find(|e| e.0.eq_ignore_ascii_case(n)).map(|e| e.1);
    assert_eq!(ex("cache"), Some(47), "{:?}", p.excluded);
    assert_eq!(ex("network"), Some(50));
    assert_eq!(ex("logs"), Some(30));
    // the user checks Partitions (default-unchecked): selection is by id, `checked` is not consulted; bytes equal what is copied
    assert!(!part.checked);
    let ids = [by_name(&p, "data").id, by_name(&p, "Partitions").id];
    let m = run_backup(&p, &ids, owner(&a, "Quokka"), install_dir(&s, owner(&a, "Quokka")).as_deref(), "0.5.2").unwrap().unwrap();
    let mut got: Vec<(String, u64)> = m.entries.iter().map(|e| (e.original.file_name().unwrap().to_string_lossy().into_owned(), e.bytes)).collect();
    got.sort();
    assert_eq!(got, [("Partitions".to_string(), 24), ("data".to_string(), 100)]);
}

#[test]
fn locallow_whole_root_candidates() {
    let d = vol();
    put(d.path(), r"Games\Hollow Knight\hk.exe", 1000);
    let r = r"Users\u\AppData\LocalLow\Team Cherry\Hollow Knight";
    put(d.path(), &format!(r"{r}\user1.dat"), 100);
    put(d.path(), &format!(r"{r}\Slots\s1.dat"), 200);
    put(d.path(), &format!(r"{r}\Player.log"), 9);
    let (_, _, p) = prev(d.path(), "Hollow Knight", r"Games\Hollow Knight");
    let names: Vec<String> = p.candidates.iter().map(|c| c.path.file_name().unwrap().to_string_lossy().into_owned()).collect();
    assert_eq!(names, ["Slots", "user1.dat"], "root's direct children; the log is excluded");
    assert!(p.candidates.iter().all(|c| c.checked));
    assert_eq!(p.excluded, [("Player.log".to_string(), 9)]);
}

#[test]
fn nested_roots_give_one_row_per_path() {
    let d = vol();
    put(d.path(), r"Program Files\Zeta\Zeta.exe", 1000);
    let r = r"Users\u\AppData\Roaming\Zeta";
    put(d.path(), &format!(r"{r}\Saved\keep.sav"), 10);
    put_big(d.path(), &format!(r"{r}\Saved\big\b.bin"), 250 * MB);
    put(d.path(), &format!(r"{r}\other.cfg"), 5);
    let (s, a) = setup_app(d.path(), "Zeta", r"Program Files\Zeta");
    let mut o = owner(&a, "Zeta").clone();
    // a second location whose root lies inside the first one's root
    let outer = o.locations.iter().find(|l| s.path_of(l.node) == d.path().join(r)).expect("roaming location").clone();
    let saved = s.children_by_size(outer.node).into_iter().find(|&n| s.path_of(n) == d.path().join(format!(r"{r}\Saved"))).unwrap();
    o.locations.push(Location { node: saved, ..outer });
    let p = preview(&s, &a, &o, &d.path().join("backups"), SystemTime::now());
    let names: Vec<String> = p.candidates.iter().map(|c| c.path.file_name().unwrap().to_string_lossy().into_owned()).collect();
    assert_eq!(names, ["other.cfg", "Saved"], "{:?}", p.candidates);
    assert_eq!(by_name(&p, "Saved").bytes, 10 + 250 * MB, "counted once");
    assert!(!by_name(&p, "Saved").checked, "big folder inside is not hidden by a second root");
}

fn small_children(d: &Path, n: usize) -> BackupPreview {
    put(d, r"Program Files\Pelican\Pelican.exe", 1000);
    for i in 0..n {
        put(d, &format!(r"Users\u\AppData\Roaming\Pelican\f{i:02}.cfg"), 10);
    }
    prev(d, "Pelican", r"Program Files\Pelican").2
}

#[test]
fn group_boundary_50_not_grouped_51_grouped() {
    // group_over = 50 in rules/attribution.toml [backup]
    let d = vol();
    let p = small_children(d.path(), 50);
    assert_eq!(p.candidates.len(), 50);
    assert!(p.candidates.iter().all(|c| c.kind == CandKind::File));
    let d = vol();
    let p = small_children(d.path(), 51);
    assert_eq!(p.candidates.len(), 1);
    assert!(matches!(&p.candidates[0].kind, CandKind::Group(m) if m.len() == 51));
}

#[test]
fn group_backup_copies_files_and_dirs_at_right_paths() {
    let d = vol();
    put(d.path(), r"Program Files\Heron\Heron.exe", 1000);
    let r = r"Users\u\AppData\Roaming\Heron";
    for i in 0..30 {
        put(d.path(), &format!(r"{r}\f{i:02}.cfg"), 10);
        put(d.path(), &format!(r"{r}\d{i:02}\sub\x.dat"), 20);
    }
    let (s, a, p) = prev(d.path(), "Heron", r"Program Files\Heron");
    assert_eq!(p.candidates.len(), 1);
    assert!(matches!(&p.candidates[0].kind, CandKind::Group(m) if m.len() == 60));
    let o = owner(&a, "Heron");
    let m = bk(&p, o, install_dir(&s, o).as_deref(), "0.5.2");
    assert_eq!(m.entries.len(), 60);
    assert_eq!(m.entries.iter().map(|e| e.files).sum::<u64>(), 60);
    assert_eq!(m.entries.iter().map(|e| e.bytes).sum::<u64>(), 30 * 10 + 30 * 20);
    let at = |name: &str| m.entries.iter().find(|e| e.original == d.path().join(r).join(name)).unwrap_or_else(|| panic!("{name}"));
    let (f, dd) = (at("f00.cfg"), at("d29"));
    assert_eq!((f.kind, dd.kind), (EntryKind::File, EntryKind::Dir));
    assert_eq!(files_under(&p.dest.join(&f.dir)), ["f00.cfg"]);
    assert_eq!(files_under(&p.dest.join(&dd.dir)), [r"sub\x.dat"]);
}

fn all(p: &BackupPreview) -> Vec<u32> {
    p.checked().map(|c| c.id).collect()
}

fn bk(p: &BackupPreview, o: &Owner, install: Option<&Path>, v: &str) -> Manifest {
    run_backup(p, &all(p), o, install, v).unwrap().unwrap()
}

fn id_of(p: &BackupPreview, name: &str) -> u32 {
    by_name(p, name).id
}

fn heron(d: &Path) -> (Scan, Attribution, BackupPreview) {
    put(d, r"Program Files\Heron\Heron.exe", 1000);
    let r = r"Users\u\AppData\Roaming\Heron";
    put(d, &format!(r"{r}\settings.ini"), 7);
    put(d, &format!(r"{r}\Saves\s1.dat"), 20);
    put(d, &format!(r"{r}\Extra\e.dat"), 30);
    prev(d, "Heron", r"Program Files\Heron")
}

#[test]
fn only_checked_candidates_copied() {
    let d = vol();
    let (s, a, p) = heron(d.path());
    let o = owner(&a, "Heron");
    let m = run_backup(&p, &[id_of(&p, "Saves")], o, install_dir(&s, o).as_deref(), "0.5.2").unwrap().unwrap();
    assert_eq!(m.version, 2);
    assert_eq!(m.entries.len(), 1);
    assert_eq!(m.entries[0].original, d.path().join(r"Users\u\AppData\Roaming\Heron\Saves"));
    assert_eq!(m.entries[0].kind, EntryKind::Dir);
    assert_eq!(files_under(&p.dest), [r"1\s1.dat", "manifest.json"]);
}

#[test]
fn group_candidate_copies_members() {
    let d = vol();
    put(d.path(), r"Program Files\Heron\Heron.exe", 1000);
    let r = r"Users\u\AppData\Roaming\Heron";
    for i in 0..30 {
        put(d.path(), &format!(r"{r}\f{i:02}.cfg"), 10);
        put(d.path(), &format!(r"{r}\d{i:02}\x.dat"), 20);
    }
    let (_s, a, p) = prev(d.path(), "Heron", r"Program Files\Heron");
    assert_eq!(p.candidates.len(), 1);
    let m = run_backup(&p, &[p.candidates[0].id], owner(&a, "Heron"), None, "0.5.2").unwrap().unwrap();
    assert_eq!(m.entries.len(), 60);
    assert_eq!(m.entries.iter().filter(|e| e.kind == EntryKind::File).count(), 30);
    assert!(m.entries.iter().all(|e| e.files == 1 && e.original.starts_with(d.path().join(r))));
}

#[test]
fn non_subset_selection_rejected() {
    let d = vol();
    let (_s, a, p) = heron(d.path());
    let r = run_backup(&p, &[id_of(&p, "Saves"), 999], owner(&a, "Heron"), None, "0.5.2");
    assert!(matches!(&r, Err(BackupError::Io(m)) if m == "목록이 바뀌었습니다. 다시 열어 주세요"), "{r:?}");
    assert!(!p.dest.exists());
}

#[test]
fn empty_selection_runs_uninstall_without_backup() {
    let d = vol();
    let (_s, a, p) = heron(d.path());
    let o = owner(&a, "Heron");
    let marker = d.path().join("ran.txt");
    let m = fake(d.path(), &format!("echo x> \"{}\"", marker.display()));
    let f = backup_then_uninstall(&p, &[], o, None, &m, "0.5.2", &AtomicBool::new(false), &|| {}).unwrap();
    assert!(matches!(f, Flow::Ran { manifest: None, outcome: RunOutcome::Exited(0) }), "{f:?}");
    assert!(marker.exists());
    assert!(!p.dest.exists());
}

#[test]
fn file_entry_restores_as_file() {
    let d = vol();
    let (s, a, p) = heron(d.path());
    let o = owner(&a, "Heron");
    let m = run_backup(&p, &[id_of(&p, "settings.ini")], o, install_dir(&s, o).as_deref(), "0.5.2").unwrap().unwrap();
    let ini = d.path().join(r"Users\u\AppData\Roaming\Heron\settings.ini");
    assert_eq!((m.entries[0].kind, &m.entries[0].original), (EntryKind::File, &ini));
    let j: serde_json::Value = serde_json::from_str(&fs::read_to_string(p.dest.join("manifest.json")).unwrap()).unwrap();
    assert_eq!((j["version"].clone(), j["entries"][0]["kind"].clone()), (2.into(), "file".into()));
    fs::write(&ini, b"changed!!").unwrap();
    let plan = restore_plan(&m, &p.dest, &s, &a, false);
    assert_eq!((plan.blocked, plan.overwrite_files), (None, 1));
    assert_eq!(restore(&plan).unwrap(), 1);
    assert_eq!(fs::metadata(&ini).unwrap().len(), 7);
}

#[test]
fn v1_manifest_still_restores() {
    let d = vol();
    let (s, a, _p) = heron(d.path());
    let o = owner(&a, "Heron");
    let bk_dir = d.path().join(r"backups\Heron\2026-01-01_1000");
    put(&bk_dir, r"1\s1.dat", 3);
    let orig = d.path().join(r"Users\u\AppData\Roaming\Heron\Saves");
    let j = serde_json::json!({"version":1,"owner":{"name":"Heron","key":o.key},"install_dir":null,"created_at":"2026-01-01 10:00","app_version":"0.5.1",
        "entries":[{"dir":"1","original":orig,"files":1,"bytes":3}]});
    fs::write(bk_dir.join("manifest.json"), j.to_string()).unwrap();
    let l = list(&d.path().join("backups"));
    let Listed::Ok { manifest, .. } = &l[0] else { panic!("{l:?}") };
    assert_eq!((manifest.version, manifest.entries[0].kind), (1, EntryKind::Dir));
    let plan = restore_plan(manifest, &bk_dir, &s, &a, false);
    assert_eq!(restore(&plan).unwrap(), 1);
    assert_eq!(fs::metadata(orig.join("s1.dat")).unwrap().len(), 3);
}

#[test]
fn unselected_default_checked_row_skipped_and_duplicate_ids_ignored() {
    let d = vol();
    let (_s, a, p) = heron(d.path());
    assert!(by_name(&p, "Saves").checked && by_name(&p, "Extra").checked);
    let id = id_of(&p, "Saves");
    let m = run_backup(&p, &[id, id], owner(&a, "Heron"), None, "0.5.2").unwrap().unwrap();
    assert_eq!(m.entries.len(), 1);
    assert_eq!(files_under(&p.dest), [r"1\s1.dat", "manifest.json"]);
}

#[test]
fn v1_single_file_manifest_restores_file() {
    let d = vol();
    let (s, a, _p) = heron(d.path());
    let o = owner(&a, "Heron");
    let bk_dir = d.path().join(r"backups\Heron\2026-01-01_1000");
    put(&bk_dir, "1/settings.ini", 3);
    let parent = d.path().join(r"Users\u\AppData\Roaming\Heron");
    let j = serde_json::json!({"version":1,"owner":{"name":"Heron","key":o.key},"install_dir":null,"created_at":"2026-01-01 10:00","app_version":"0.5.1",
        "entries":[{"dir":"1","original":parent,"files":1,"bytes":3}]});
    fs::write(bk_dir.join("manifest.json"), j.to_string()).unwrap();
    fs::remove_file(parent.join("settings.ini")).unwrap();
    let l = list(&d.path().join("backups"));
    let Listed::Ok { manifest, .. } = &l[0] else { panic!("{l:?}") };
    let plan = restore_plan(manifest, &bk_dir, &s, &a, false);
    assert_eq!(restore(&plan).unwrap(), 1);
    assert_eq!(fs::metadata(parent.join("settings.ini")).unwrap().len(), 3);
}

/// A5: settings of an app under the real Documents (in OneDrive) are backup candidates, as under `{profile}\Documents`.
#[test]
fn backup_candidates_include_onedrive_documents_app_settings() {
    let d = vol();
    let r = d.path();
    put(r, r"Program Files\SomeApp\some.exe", 1000);
    put(r, r"Users\u\OneDrive\문서\SomeApp\Config\config.json", 200);
    put(r, r"Users\u\OneDrive\문서\SomeApp\Logs\l.log", 300);
    let docs = r.join(r"Users\u\OneDrive\문서");
    let s = scan(r, &|_| {}).unwrap();
    let inv = Inventory { apps: vec![app_named("SomeApp", r.join(r"Program Files\SomeApp"))], warnings: vec![] };
    let ctx = Context { documents: Some(docs), saved_games: None, ..Context::for_volume(r) };
    let a = attribute(&s, &inv, &ctx);
    let o = owner(&a, "SomeApp");
    let p = preview(&s, &a, o, &r.join("backups"), SystemTime::now());
    assert_eq!(rel_sources(r, &p), [r"users\u\onedrive\문서\someapp\config\config.json"]);
}
