//! Deletes for real, but only inside a `tempfile::tempdir()`: `exec` asserts every plan root is inside it.
use disk_god_core::attribution::inventory::{AppKind, InstalledApp, Inventory};
use disk_god_core::attribution::*;
use disk_god_core::cleanup::*;
use disk_god_core::scan::*;
use disk_god_core::suggest::*;
use std::fs;
use std::os::windows::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::AtomicBool;
use std::sync::Mutex;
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

/// `link` and `target` must both be inside the test's tempdir.
fn junction(link: &Path, target: &Path) {
    let out = Command::new("cmd").args(["/c", "mklink", "/J"]).arg(link).arg(target).output().unwrap();
    assert!(out.status.success(), "mklink: {}", String::from_utf8_lossy(&out.stderr));
}

fn foo_game(r: &Path) -> InstalledApp {
    InstalledApp {
        name: "Foo".into(),
        publisher: None,
        kind: AppKind::Game,
        source: "Steam 설치 정보",
        install_path: Some(r.join(r"Games\Foo")),
        last_played: None,
        steam_appid: None,
        playtime_min: None,
        uninstall: None,
        uninstall_key: None,
        version: None,
    }
}

/// Plan for every suggestion (removable and rebuildable) of the tree under `r`.
fn plan_all(r: &Path, apps: Vec<InstalledApp>) -> CleanupPlan {
    let s = scan(r, &|_| {}).unwrap();
    let a = attribute(&s, &Inventory { apps, warnings: vec![] }, &Context::for_volume(r));
    let v = suggest(&s, &a, &Default::default(), SystemTime::now());
    let picks: Vec<&Suggestion> = v.iter().collect();
    let ctx = CleanupContext {
        volume_root: r.to_path_buf(),
        current_profile: r.join(r"Users\u"),
        all_profiles: vec![r.join(r"Users\u")],
        onedrive_roots: vec![],
        documents: None,
        saved_games: None,
    };
    let p = plan(&s, &a, &picks, &ctx);
    assert!(!p.roots().is_empty(), "empty plan; rejected: {:?}", p.rejected());
    p
}

/// Must run before every `execute`: refuses any plan root (path or anchor) outside the tempdir.
fn guard(d: &tempfile::TempDir, p: &CleanupPlan) {
    for root in p.roots() {
        assert!(root.path.starts_with(d.path()) && root.anchor.starts_with(d.path()), "outside tempdir: {root:?}");
    }
}

fn exec(d: &tempfile::TempDir, p: &CleanupPlan, cancel: bool) -> CleanupResult {
    guard(d, p);
    execute(p, &AtomicBool::new(cancel), &|_| {})
}

/// `n` bytes on the scan's basis: rounded up to the tempdir volume's cluster.
fn alloc(d: &tempfile::TempDir, n: u64) -> u64 {
    let c = disk_god_core::volume::volume_info(d.path()).unwrap().cluster_size;
    n.div_ceil(c) * c
}

fn deleted(res: &CleanupResult) -> u64 {
    res.items.iter().map(|i| i.files_deleted).sum()
}

fn skips(res: &CleanupResult) -> Vec<(PathBuf, SkipReason)> {
    res.items.iter().flat_map(|i| i.skipped.iter().map(|s| (s.path.clone(), s.reason))).collect()
}

#[test]
fn contents_mode_keeps_root() {
    let d = vol();
    let r = d.path();
    put(r, r"Games\Foo\Logs\a.log", 3000);
    put(r, r"Games\Foo\Logs\old\b.log", 5000);
    let p = plan_all(r, vec![foo_game(r)]);
    guard(&d, &p);
    let calls = Mutex::new(Vec::new());
    let res = execute(&p, &AtomicBool::new(false), &|n| calls.lock().unwrap().push(n));
    assert!(r.join(r"Games\Foo\Logs").is_dir());
    assert_eq!(fs::read_dir(r.join(r"Games\Foo\Logs")).unwrap().count(), 0);
    assert_eq!(deleted(&res), 2);
    assert_eq!(res.freed, alloc(&d, 3000) + alloc(&d, 5000));
    assert!(!res.stopped && skips(&res).is_empty());
    assert_eq!(res.items.len(), p.items().len());
    assert_eq!(res.items[0].key, p.items()[0].key);
    assert_eq!(calls.into_inner().unwrap().last(), Some(&2));
}

#[test]
fn whole_mode_removes_root() {
    let d = vol();
    let r = d.path();
    put(r, r"Users\u\Documents\p\package.json", 100);
    put(r, r"Users\u\Documents\p\node_modules\x.js", 3000);
    put(r, r"Users\u\Documents\p\node_modules\sub\y.js", 3000);
    put(r, r"Games\Foo\crash.dmp", 1000);
    put(r, r"Games\Foo\main.pak", 10);
    let p = plan_all(r, vec![foo_game(r)]);
    let res = exec(&d, &p, false);
    assert!(!r.join(r"Users\u\Documents\p\node_modules").exists());
    assert!(r.join(r"Users\u\Documents\p\package.json").exists());
    assert!(!r.join(r"Games\Foo\crash.dmp").exists());
    assert!(r.join(r"Games\Foo\main.pak").exists());
    assert_eq!(deleted(&res), 3);
    assert!(skips(&res).is_empty(), "{:?}", skips(&res));
}

#[test]
fn junction_inside_cache_not_followed() {
    let d = vol();
    let r = d.path();
    put(r, r"Games\Foo\Cache\a.bin", 3000);
    put(r, r"Outside\keep.txt", 3000);
    junction(&r.join(r"Games\Foo\Cache\link"), &r.join("Outside"));
    let p = plan_all(r, vec![foo_game(r)]);
    let res = exec(&d, &p, false);
    assert!(r.join(r"Outside\keep.txt").exists());
    assert!(!r.join(r"Games\Foo\Cache\a.bin").exists());
    assert_eq!(skips(&res), vec![(r.join(r"Games\Foo\Cache\link"), SkipReason::Link)]);
    assert_eq!(deleted(&res), 1);
}

#[test]
fn locked_file_skipped_as_in_use() {
    let d = vol();
    let r = d.path();
    put(r, r"Games\Foo\Logs\a.log", 3000);
    put(r, r"Games\Foo\Logs\b.log", 3000);
    let p = plan_all(r, vec![foo_game(r)]);
    let lock = fs::OpenOptions::new().read(true).share_mode(0).open(r.join(r"Games\Foo\Logs\a.log")).unwrap();
    let res = exec(&d, &p, false);
    drop(lock);
    assert!(r.join(r"Games\Foo\Logs\a.log").exists());
    assert!(!r.join(r"Games\Foo\Logs\b.log").exists());
    assert_eq!(skips(&res), vec![(r.join(r"Games\Foo\Logs\a.log"), SkipReason::InUse)]);
    assert!(!res.items[0].skipped[0].detail.is_empty());
}

#[test]
fn readonly_file_deleted() {
    let d = vol();
    let r = d.path();
    put(r, r"Games\Foo\Logs\ro.log", 3000);
    let f = r.join(r"Games\Foo\Logs\ro.log");
    let mut perm = fs::metadata(&f).unwrap().permissions();
    perm.set_readonly(true);
    fs::set_permissions(&f, perm).unwrap();
    let p = plan_all(r, vec![foo_game(r)]);
    let res = exec(&d, &p, false);
    assert!(!f.exists());
    assert_eq!((deleted(&res), res.freed), (1, alloc(&d, 3000)));
    assert!(skips(&res).is_empty());
}

#[test]
fn vhdx_inside_dev_cache_skipped() {
    let d = vol();
    let r = d.path();
    put(r, r"Users\u\Documents\p\package.json", 100);
    put(r, r"Users\u\Documents\p\node_modules\x.js", 3000);
    put(r, r"Users\u\Documents\p\node_modules\d\disk.VHDX", 3000);
    let p = plan_all(r, vec![]);
    let res = exec(&d, &p, false);
    let vhdx = r.join(r"Users\u\Documents\p\node_modules\d\disk.VHDX");
    assert!(vhdx.exists());
    assert!(!r.join(r"Users\u\Documents\p\node_modules\x.js").exists());
    assert_eq!(skips(&res), vec![(vhdx, SkipReason::VirtualDisk)]);
    assert_eq!(deleted(&res), 1);
}

#[test]
fn freed_counts_only_deleted_files() {
    let d = vol();
    let r = d.path();
    put(r, r"Games\Foo\Logs\big.log", 50_000);
    put(r, r"Games\Foo\Logs\b.log", 3000);
    let p = plan_all(r, vec![foo_game(r)]);
    let lock = fs::OpenOptions::new().read(true).share_mode(0).open(r.join(r"Games\Foo\Logs\big.log")).unwrap();
    let res = exec(&d, &p, false);
    drop(lock);
    assert_eq!(res.freed, alloc(&d, 3000));
    assert_eq!(res.items.iter().map(|i| i.freed).sum::<u64>(), res.freed);
}

#[test]
fn hardlinked_file_counted_once() {
    let d = vol();
    let r = d.path();
    put(r, r"Games\Foo\Logs\plain.log", 3000);
    // one link inside the root, one outside: nothing freed for it
    put(r, r"Games\Foo\Logs\shared.log", 20_000);
    fs::create_dir_all(r.join("Outside")).unwrap();
    fs::hard_link(r.join(r"Games\Foo\Logs\shared.log"), r.join(r"Outside\shared.log")).unwrap();
    // two links both inside the root: counted once in total
    put(r, r"Games\Foo\Logs\twin1.log", 40_000);
    fs::hard_link(r.join(r"Games\Foo\Logs\twin1.log"), r.join(r"Games\Foo\Logs\twin2.log")).unwrap();
    let p = plan_all(r, vec![foo_game(r)]);
    let res = exec(&d, &p, false);
    assert!(r.join(r"Outside\shared.log").exists());
    assert_eq!(fs::read(r.join(r"Outside\shared.log")).unwrap().len(), 20_000);
    assert_eq!(deleted(&res), 4);
    assert_eq!(res.freed, alloc(&d, 3000) + alloc(&d, 40_000));
}

#[test]
fn ancestor_replaced_after_plan_skipped() {
    let d = vol();
    let r = d.path();
    put(r, r"Games\Foo\Logs\a.log", 3000);
    put(r, r"Outside2\Logs\keep.txt", 3000);
    let p = plan_all(r, vec![foo_game(r)]);
    fs::remove_dir_all(r.join(r"Games\Foo")).unwrap();
    junction(&r.join(r"Games\Foo"), &r.join("Outside2"));
    let res = exec(&d, &p, false);
    assert!(r.join(r"Outside2\Logs\keep.txt").exists());
    assert_eq!(skips(&res), vec![(r.join(r"Games\Foo\Logs"), SkipReason::Link)]);
    assert_eq!(deleted(&res), 0);
}

#[test]
fn file_root_swapped_for_folder_skipped() {
    let d = vol();
    let r = d.path();
    put(r, r"Games\Foo\crash.dmp", 1000);
    let p = plan_all(r, vec![foo_game(r)]);
    fs::remove_file(r.join(r"Games\Foo\crash.dmp")).unwrap();
    put(r, r"Games\Foo\crash.dmp\inner.txt", 100);
    let res = exec(&d, &p, false);
    assert!(r.join(r"Games\Foo\crash.dmp\inner.txt").exists());
    assert_eq!(skips(&res), vec![(r.join(r"Games\Foo\crash.dmp"), SkipReason::Other)]);
    assert_eq!(deleted(&res), 0);
}

#[test]
fn cancel_stops_and_reports_partial() {
    let d = vol();
    let r = d.path();
    put(r, r"Games\Foo\Logs\a.log", 3000);
    put(r, r"Games\Foo\Logs\b.log", 3000);
    let p = plan_all(r, vec![foo_game(r)]);
    let res = exec(&d, &p, true);
    assert!(res.stopped);
    assert_eq!((deleted(&res), res.freed), (0, 0));
    assert!(r.join(r"Games\Foo\Logs\a.log").exists() && r.join(r"Games\Foo\Logs\b.log").exists());
}

#[test]
fn root_replaced_after_plan_skipped() {
    let d = vol();
    let r = d.path();
    put(r, r"Games\Foo\Logs\a.log", 3000);
    put(r, r"Outside\keep.txt", 3000);
    let p = plan_all(r, vec![foo_game(r)]);
    fs::remove_dir_all(r.join(r"Games\Foo\Logs")).unwrap();
    junction(&r.join(r"Games\Foo\Logs"), &r.join("Outside"));
    let res = exec(&d, &p, false);
    assert!(r.join(r"Outside\keep.txt").exists());
    assert_eq!(skips(&res), vec![(r.join(r"Games\Foo\Logs"), SkipReason::Link)]);
    assert_eq!(deleted(&res), 0);
}

#[test]
fn long_path_file_freed_counted() {
    let d = vol();
    let r = d.path();
    let deep = vec!["x".repeat(60); 5].join("\\");
    let rel = format!(r"Games\Foo\Logs\{deep}\a.log");
    assert!(r.join(&rel).as_os_str().len() > 260);
    put(r, &rel, 3000);
    let p = plan_all(r, vec![foo_game(r)]);
    let res = exec(&d, &p, false);
    assert!(!r.join(&rel).exists());
    assert_eq!(deleted(&res), 1);
    assert_eq!(res.freed, alloc(&d, 3000));
}

#[test]
fn folder_that_gains_database_after_plan_skipped() {
    let d = vol();
    let r = d.path();
    put(r, r"Games\Foo\Cache\a.bin", 3000);
    put(r, r"Games\Foo\Cache\store\000003.log", 3000);
    let p = plan_all(r, vec![foo_game(r)]);
    put(r, r"Games\Foo\Cache\store\CURRENT", 16);
    let res = exec(&d, &p, false);
    assert!(!r.join(r"Games\Foo\Cache\a.bin").exists());
    assert!(r.join(r"Games\Foo\Cache\store\000003.log").exists() && r.join(r"Games\Foo\Cache\store\CURRENT").exists());
    assert_eq!(deleted(&res), 1);
    let sk = &res.items[0].skipped;
    assert_eq!(sk.len(), 1, "{sk:?}");
    assert_eq!((sk[0].path.clone(), sk[0].reason, sk[0].detail.as_str()), (r.join(r"Games\Foo\Cache\store"), SkipReason::Other, "데이터베이스 폴더"));
}

#[test]
fn cleanup_keeps_cache_folder_with_sqlite_whole() {
    let d = vol();
    let r = d.path();
    put(r, r"Games\Foo\Cache\a.bin", 3000);
    let p = plan_all(r, vec![foo_game(r)]);
    // the store appears only after the scan: the run-time recheck keeps the folder whole
    put(r, r"Games\Foo\Cache\cookies.sqlite", 16);
    let res = exec(&d, &p, false);
    assert!(r.join(r"Games\Foo\Cache\a.bin").exists() && r.join(r"Games\Foo\Cache\cookies.sqlite").exists());
    assert_eq!(deleted(&res), 0);
    let sk = &res.items[0].skipped;
    assert_eq!((sk[0].path.clone(), sk[0].detail.as_str()), (r.join(r"Games\Foo\Cache"), "데이터베이스 폴더"));
}

#[test]
fn cleanup_still_deletes_cache_with_thumbs_db() {
    let d = vol();
    let r = d.path();
    put(r, r"Games\Foo\Cache\a.bin", 3000);
    put(r, r"Games\Foo\Cache\Thumbs.db", 3000);
    let p = plan_all(r, vec![foo_game(r)]);
    let res = exec(&d, &p, false);
    assert!(!r.join(r"Games\Foo\Cache\a.bin").exists() && !r.join(r"Games\Foo\Cache\Thumbs.db").exists());
    assert!(skips(&res).is_empty(), "{:?}", skips(&res));
}

#[test]
fn undeletable_empty_dir_counts_as_left_dir() {
    use std::os::windows::fs::OpenOptionsExt;
    let d = vol();
    let r = d.path();
    put(r, r"Games\Foo\Logs\a.log", 3000);
    fs::create_dir_all(r.join(r"Games\Foo\Logs\empty")).unwrap();
    let p = plan_all(r, vec![foo_game(r)]);
    // FILE_FLAG_BACKUP_SEMANTICS handle that allows read/write sharing but not delete (like a process's current
    // directory): the folder can still be listed (it is empty) but remove_dir fails with a sharing violation.
    // (share_mode(0) would also block listing, which is then rightly reported as in-use.)
    let lock = fs::OpenOptions::new().read(true).share_mode(3).custom_flags(0x0200_0000).open(r.join(r"Games\Foo\Logs\empty")).unwrap();
    let res = exec(&d, &p, false);
    drop(lock);
    assert!(r.join(r"Games\Foo\Logs\empty").exists());
    assert_eq!(res.items[0].left_dirs, 1);
    assert!(skips(&res).is_empty(), "{:?}", skips(&res));
}
