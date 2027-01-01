//! Every path here lives inside a `tempfile::tempdir()`; nothing is deleted (plan only).
use disk_god_core::attribution::inventory::{AppKind, InstalledApp, Inventory};
use disk_god_core::attribution::*;
use disk_god_core::cleanup::*;
use disk_god_core::scan::*;
use disk_god_core::suggest::*;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, SystemTime};

fn put(root: &Path, rel: &str, size: usize) {
    let p = root.join(rel);
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    fs::write(p, vec![7u8; size]).unwrap();
}

fn put_at(root: &Path, rel: &str, t: SystemTime) {
    put(root, rel, 100);
    fs::OpenOptions::new().write(true).open(root.join(rel)).unwrap().set_modified(t).unwrap();
}

fn vol() -> tempfile::TempDir {
    let d = tempfile::tempdir().unwrap();
    fs::create_dir_all(d.path().join(r"Users\u")).unwrap();
    fs::create_dir_all(d.path().join(r"Users\other")).unwrap();
    d
}

/// `link` and `target` must both be inside the test's tempdir.
fn junction(link: &Path, target: &Path) {
    let out = Command::new("cmd").args(["/c", "mklink", "/J"]).arg(link).arg(target).output().unwrap();
    assert!(out.status.success(), "mklink: {}", String::from_utf8_lossy(&out.stderr));
}

fn app(name: &str, install: Option<PathBuf>) -> InstalledApp {
    InstalledApp {
        name: name.into(),
        publisher: None,
        kind: AppKind::Game,
        source: "Steam 설치 정보",
        install_path: install,
        last_played: None,
        steam_appid: None,
        playtime_min: None,
        uninstall: None,
        uninstall_key: None,
        version: None,
    }
}

struct Fx {
    s: Scan,
    a: Attribution,
    v: Vec<Suggestion>,
}

fn run(root: &Path, apps: Vec<InstalledApp>) -> Fx {
    run_at(root, apps, SystemTime::now())
}

fn run_at(root: &Path, apps: Vec<InstalledApp>, now: SystemTime) -> Fx {
    let s = scan(root, &|_| {}).unwrap();
    let a = attribute(&s, &Inventory { apps, warnings: vec![] }, &Context::for_volume(root));
    let v = suggest(&s, &a, &Default::default(), now);
    Fx { s, a, v }
}

fn ctx(root: &Path) -> CleanupContext {
    CleanupContext {
        volume_root: root.to_path_buf(),
        current_profile: root.join(r"Users\u"),
        all_profiles: vec![root.join(r"Users\other"), root.join(r"Users\u")],
        onedrive_roots: vec![],
        documents: None,
        saved_games: None,
    }
}

impl Fx {
    fn plan(&self, root: &Path, picks: &[&Suggestion]) -> CleanupPlan {
        plan(&self.s, &self.a, picks, &ctx(root))
    }
    fn node(&self, root: &Path, rel: &str) -> NodeId {
        let want = root.join(rel);
        (0..self.s.nodes.len() as NodeId).find(|&i| self.s.path_of(i) == want).unwrap_or_else(|| panic!("no node {rel}"))
    }
    fn removable(&self, name: &str) -> &Suggestion {
        self.v
            .iter()
            .find(|x| x.name == name && matches!(x.kind, SuggestKind::Removable { .. }))
            .unwrap_or_else(|| panic!("no removable {name}"))
    }
    fn rebuildable(&self) -> Vec<&Suggestion> {
        self.v.iter().filter(|x| matches!(x.kind, SuggestKind::Rebuildable { .. })).collect()
    }
}

fn paths(p: &CleanupPlan) -> Vec<PathBuf> {
    p.roots().iter().map(|r| r.path.clone()).collect()
}

fn reason(p: &CleanupPlan, path: &Path) -> &'static str {
    p.rejected().iter().find(|r| r.path == path).unwrap_or_else(|| panic!("{path:?} not rejected: {:?}", p.rejected())).reason
}

fn foo_game(d: &Path) -> InstalledApp {
    app("Foo", Some(d.join(r"Games\Foo")))
}

#[test]
fn junction_root_rejected() {
    let d = vol();
    let r = d.path();
    put(r, r"Games\Foo\Logs\a.log", 3000);
    put(r, r"elsewhere\keep.txt", 3000);
    junction(&r.join(r"Games\Foo\cache"), &r.join("elsewhere"));
    let f = run(r, vec![foo_game(r)]);
    let mut s = f.removable("Foo").clone();
    s.roots.push(f.node(r, r"Games\Foo\cache"));
    let p = f.plan(r, &[&s]);
    assert_eq!(reason(&p, &r.join(r"Games\Foo\cache")), "링크 또는 클라우드 파일");
    assert_eq!(paths(&p), vec![r.join(r"Games\Foo\Logs")]);
}

#[test]
fn root_replaced_by_junction_rejected() {
    let d = vol();
    let r = d.path();
    put(r, r"Games\Foo\Logs\a.log", 3000);
    put(r, r"elsewhere\keep.txt", 3000);
    let f = run(r, vec![foo_game(r)]);
    fs::remove_dir_all(r.join(r"Games\Foo\Logs")).unwrap();
    junction(&r.join(r"Games\Foo\Logs"), &r.join("elsewhere"));
    let p = f.plan(r, &[f.removable("Foo")]);
    assert_eq!(reason(&p, &r.join(r"Games\Foo\Logs")), "링크 또는 클라우드 파일");
    assert!(p.roots().is_empty() && p.items().is_empty());
}

#[test]
fn ancestor_replaced_by_junction_rejected() {
    let d = vol();
    let r = d.path();
    put(r, r"Games\Foo\sub\Logs\a.log", 3000);
    put(r, r"elsewhere\Logs\keep.log", 3000);
    let f = run(r, vec![foo_game(r)]);
    fs::remove_dir_all(r.join(r"Games\Foo\sub")).unwrap();
    junction(&r.join(r"Games\Foo\sub"), &r.join("elsewhere"));
    let p = f.plan(r, &[f.removable("Foo")]);
    assert_eq!(reason(&p, &r.join(r"Games\Foo\sub\Logs")), "링크 또는 클라우드 파일");
    assert!(p.roots().is_empty());
}

#[test]
fn missing_root_skipped() {
    let d = vol();
    let r = d.path();
    put(r, r"Games\Foo\Logs\a.log", 3000);
    put(r, r"Games\Foo\crash.dmp", 1000);
    let f = run(r, vec![foo_game(r)]);
    fs::remove_dir_all(r.join(r"Games\Foo\Logs")).unwrap();
    let p = f.plan(r, &[f.removable("Foo")]);
    assert_eq!(reason(&p, &r.join(r"Games\Foo\Logs")), "이미 없음");
    assert_eq!(paths(&p), vec![r.join(r"Games\Foo\crash.dmp")]);
}

#[test]
fn outside_owner_rejected() {
    let d = vol();
    let r = d.path();
    put(r, r"Games\Foo\Logs\a.log", 3000);
    put(r, r"Games\Bar\Logs\b.log", 3000);
    let f = run(r, vec![foo_game(r), app("Bar", Some(r.join(r"Games\Bar")))]);
    let mut s = f.removable("Foo").clone();
    s.roots.push(f.node(r, r"Games\Bar\Logs"));
    let p = f.plan(r, &[&s]);
    assert_eq!(reason(&p, &r.join(r"Games\Bar\Logs")), "항목 밖 경로");
    assert_eq!(paths(&p), vec![r.join(r"Games\Foo\Logs")]);
}

#[test]
fn profile_and_documents_never_roots() {
    // An app "installed" at Documents makes Documents its location, so only the protected list stops it.
    let d = vol();
    let r = d.path();
    put(r, r"Users\u\Documents\Logs\a.log", 3000);
    let f = run(r, vec![app("Foo", Some(r.join(r"Users\u\Documents")))]);
    let mut s = f.removable("Foo").clone();
    s.roots.push(f.node(r, r"Users\u\Documents"));
    let p = f.plan(r, &[&s]);
    assert_eq!(reason(&p, &r.join(r"Users\u\Documents")), "보호 영역");
    assert_eq!(paths(&p), vec![r.join(r"Users\u\Documents\Logs")]);

    // A project's node_modules inside Documents is allowed.
    let d2 = vol();
    let r2 = d2.path();
    put(r2, r"Users\u\Documents\p\package.json", 100);
    put(r2, r"Users\u\Documents\p\node_modules\x.js", 3000);
    let f2 = run(r2, vec![]);
    let p2 = f2.plan(r2, &f2.rebuildable());
    assert_eq!(paths(&p2), vec![r2.join(r"Users\u\Documents\p\node_modules")]);
    assert!(p2.rejected().is_empty());
}

#[test]
fn other_profile_rejected() {
    let d = vol();
    let r = d.path();
    put(r, r"Users\other\AppData\Local\FooGame\cache\c.bin", 3000);
    let f = run(r, vec![app("FooGame", None)]);
    let s = f.v.iter().find(|x| matches!(x.kind, SuggestKind::Removable { .. })).unwrap();
    let p = f.plan(r, &[s]);
    assert_eq!(reason(&p, &r.join(r"Users\other\AppData\Local\FooGame\cache")), "다른 사용자 폴더");
    assert!(p.roots().is_empty());

    // mixed-case and verbatim (\\?\) context paths must not fail open
    let up = |p: PathBuf| PathBuf::from(p.to_string_lossy().to_uppercase());
    let verb = |p: PathBuf| PathBuf::from(format!(r"\\?\{}\", p.display()));
    let maps: [fn(PathBuf) -> PathBuf; 2] = [up, verb];
    for f2 in maps {
        let c = ctx(r);
        let c = CleanupContext {
            volume_root: f2(c.volume_root),
            current_profile: f2(c.current_profile),
            all_profiles: c.all_profiles.into_iter().map(f2).collect(),
            onedrive_roots: vec![],
            documents: None,
            saved_games: None,
        };
        let p = plan(&f.s, &f.a, &[s], &c);
        assert_eq!(reason(&p, &r.join(r"Users\other\AppData\Local\FooGame\cache")), "다른 사용자 폴더");
    }
}

#[test]
fn name_prefix_is_not_containment() {
    let d = vol();
    let r = d.path();
    put(r, r"Games\Foo\Logs\a.log", 3000);
    put(r, r"Games\Foobar\Logs\b.log", 3000);
    let f = run(r, vec![foo_game(r), app("Foobar", Some(r.join(r"Games\Foobar")))]);
    let mut s = f.removable("Foo").clone();
    s.roots.push(f.node(r, r"Games\Foobar\Logs"));
    let p = f.plan(r, &[&s]);
    assert_eq!(reason(&p, &r.join(r"Games\Foobar\Logs")), "항목 밖 경로");
}

#[test]
fn appdata_local_and_programdata_never_roots() {
    let d = vol();
    let r = d.path();
    put(r, r"Users\u\AppData\Local\Logs\a.log", 3000);
    let f = run(r, vec![app("Foo", Some(r.join(r"Users\u\AppData\Local")))]);
    let mut s = f.removable("Foo").clone();
    s.roots.push(f.node(r, r"Users\u\AppData\Local"));
    let p = f.plan(r, &[&s]);
    assert_eq!(reason(&p, &r.join(r"Users\u\AppData\Local")), "보호 영역");

    // fake volume = <tmp>\Games, so <tmp>\Games\ProgramData is "the" ProgramData (an app location in the scan)
    put(r, r"Games\ProgramData\Logs\a.log", 3000);
    let f = run(r, vec![app("Bar", Some(r.join(r"Games\ProgramData")))]);
    let mut s = f.removable("Bar").clone();
    s.roots.push(f.node(r, r"Games\ProgramData"));
    let mut c = ctx(r);
    c.volume_root = r.join("Games");
    let p = plan(&f.s, &f.a, &[&s], &c);
    assert_eq!(reason(&p, &r.join(r"Games\ProgramData")), "보호 영역");
    assert_eq!(paths(&p), vec![r.join(r"Games\ProgramData\Logs")]);
}

#[test]
fn user_data_and_vhdx_rejected() {
    let d = vol();
    let r = d.path();
    put(r, r"Games\Foo\Logs\a.log", 3000);
    put(r, r"Games\Foo\Saved\s.log", 3000);
    put(r, r"Games\Foo\disk.vhdx", 3000);
    // user-data name inside a removable folder: attribution inherits "removable", so Cache stays a root
    put(r, r"Games\Foo\Cache\saves\slot.sav", 3000);
    let f = run(r, vec![foo_game(r)]);
    let mut s = f.removable("Foo").clone();
    s.roots.push(f.node(r, r"Games\Foo\Saved\s.log"));
    s.roots.push(f.node(r, r"Games\Foo\disk.vhdx"));
    let p = f.plan(r, &[&s]);
    assert_eq!(reason(&p, &r.join(r"Games\Foo\Saved\s.log")), "보호 영역");
    assert_eq!(reason(&p, &r.join(r"Games\Foo\disk.vhdx")), "보호 영역");
    let mut got = paths(&p);
    got.sort();
    assert_eq!(got, vec![r.join(r"Games\Foo\Cache"), r.join(r"Games\Foo\Logs")]);
}

#[test]
fn not_deletable_rejected() {
    let d = vol();
    let r = d.path();
    put(r, r"Users\u\Documents\v\.venv\pyvenv.cfg", 100);
    put(r, r"Users\u\Documents\v\.venv\Lib\x.py", 3000);
    let f = run(r, vec![]);
    let rb = f.rebuildable();
    assert_eq!(rb.len(), 1);
    assert!(!rb[0].roots.is_empty());
    let p = f.plan(r, &rb);
    assert_eq!(reason(&p, &r.join(r"Users\u\Documents\v\.venv")), "지울 수 없는 항목");
    assert!(p.roots().is_empty() && p.items().is_empty());
}

#[test]
fn renamed_cache_dir_rejected() {
    let d = vol();
    let r = d.path();
    put(r, r"Games\Foo\Logs\a.log", 3000);
    let f = run(r, vec![foo_game(r)]);
    // after the scan, "Logs" is no longer a folder (a file with that name has no extension rule)
    fs::remove_dir_all(r.join(r"Games\Foo\Logs")).unwrap();
    put(r, r"Games\Foo\Logs", 10);
    let p = f.plan(r, &[f.removable("Foo")]);
    assert_eq!(reason(&p, &r.join(r"Games\Foo\Logs")), "판정이 바뀜");
    assert!(p.roots().is_empty());

    // a ① root whose name no rule calls removable
    put(r, r"Games\Foo\main.pak", 10);
    put(r, r"Games\Foo\crash.dmp", 10);
    let f = run(r, vec![foo_game(r)]);
    let mut s = f.removable("Foo").clone();
    s.roots.push(f.node(r, r"Games\Foo\main.pak"));
    let p = f.plan(r, &[&s]);
    assert_eq!(reason(&p, &r.join(r"Games\Foo\main.pak")), "판정이 바뀜");
}

#[test]
fn system_item_area_rejected() {
    let d = vol();
    let r = d.path();
    put(r, r"$Recycle.Bin\Foo\Logs\a.log", 3000);
    let f = run(r, vec![app("Foo", Some(r.join(r"$Recycle.Bin\Foo")))]);
    let p = f.plan(r, &[f.removable("Foo")]);
    assert_eq!(reason(&p, &r.join(r"$Recycle.Bin\Foo\Logs")), "보호 영역");
    assert!(p.roots().is_empty());
}

#[test]
fn overlapping_roots_deduplicated() {
    let d = vol();
    let r = d.path();
    put(r, r"Games\Foo\Cache\sub\x.log", 3000);
    put(r, r"Games\Foo\Cache\y.bin", 5000);
    let f = run(r, vec![foo_game(r)]);
    let base = f.removable("Foo");
    let mut inner = base.clone();
    inner.key = "inner".into();
    inner.roots = vec![f.node(r, r"Games\Foo\Cache\sub\x.log")];
    let p = f.plan(r, &[&inner, base]);
    assert_eq!(paths(&p), vec![r.join(r"Games\Foo\Cache")]);
    let cache = f.node(r, r"Games\Foo\Cache");
    assert_eq!(p.expected_bytes(), f.s.nodes[cache as usize].allocated);
    assert_eq!(p.items().iter().map(|i| i.expected_bytes).sum::<u64>(), p.expected_bytes());
}

#[test]
fn modes_contents_for_cache_dir_whole_for_files_and_dev() {
    let d = vol();
    let r = d.path();
    put(r, r"Games\Foo\Logs\a.log", 3000);
    put(r, r"Games\Foo\Logs\old\b.log", 3000);
    put(r, r"Games\Foo\crash.dmp", 1000);
    put(r, r"Users\u\Documents\p\package.json", 100);
    put(r, r"Users\u\Documents\p\node_modules\x.js", 3000);
    put(r, r"Users\u\Documents\p\node_modules\sub\y.js", 3000);
    let f = run(r, vec![foo_game(r)]);
    let mut picks = vec![f.removable("Foo")];
    picks.extend(f.rebuildable());
    let p = f.plan(r, &picks);
    assert!(p.rejected().is_empty(), "{:?}", p.rejected());
    let get = |rel: &str| p.roots().iter().find(|x| x.path == r.join(rel)).unwrap_or_else(|| panic!("{rel}"));
    let logs = get(r"Games\Foo\Logs");
    assert!(matches!(logs.mode, RootMode::Contents));
    assert_eq!((logs.files, logs.dirs), (2, 1));
    assert_eq!(logs.expected_bytes, f.s.nodes[f.node(r, r"Games\Foo\Logs") as usize].allocated);
    let dmp = get(r"Games\Foo\crash.dmp");
    assert!(matches!(dmp.mode, RootMode::Whole));
    assert_eq!((dmp.files, dmp.dirs), (1, 0));
    let nm = get(r"Users\u\Documents\p\node_modules");
    assert!(matches!(nm.mode, RootMode::Whole));
    assert_eq!((nm.files, nm.dirs), (2, 2));
    assert_eq!((logs.anchor.clone(), logs.is_dir), (r.join(r"Games\Foo"), true));
    assert_eq!((dmp.anchor.clone(), dmp.is_dir), (r.join(r"Games\Foo"), false));
    assert_eq!((nm.anchor.clone(), nm.is_dir), (nm.path.clone(), true));
    let foo = p.items().iter().find(|i| i.name == "Foo").unwrap();
    assert_eq!(foo.group, "removable");
    assert_eq!((foo.files, foo.dirs), (3, 1));
    assert_eq!(foo.expected_bytes, logs.expected_bytes + dmp.expected_bytes);
    assert!(p.items().iter().any(|i| i.group == "rebuildable"));
    assert_eq!(p.expected_bytes(), logs.expected_bytes + dmp.expected_bytes + nm.expected_bytes);
}

#[test]
fn onedrive_flag() {
    let d = vol();
    let r = d.path();
    put(r, r"Users\u\OneDrive\p\package.json", 100);
    put(r, r"Users\u\OneDrive\p\node_modules\x.js", 3000);
    put(r, r"Users\u\Documents\q\package.json", 100);
    put(r, r"Users\u\Documents\q\node_modules\x.js", 3000);
    let f = run(r, vec![]);
    let mut c = ctx(r);
    c.onedrive_roots = vec![r.join(r"Users\u\OneDrive")];
    let p = plan(&f.s, &f.a, &f.rebuildable(), &c);
    assert_eq!(p.items().len(), 2);
    for i in p.items() {
        assert_eq!(i.onedrive, i.name.starts_with("p "), "{}", i.name);
    }
}

#[test]
fn recent_days_for_uncounted_dev_cache() {
    let d = vol();
    let r = d.path();
    let now = SystemTime::now();
    put_at(r, r"Users\u\Documents\fresh\package.json", now - Duration::from_secs(2 * 86_400));
    put(r, r"Users\u\Documents\fresh\node_modules\x.js", 3000);
    put_at(r, r"Users\u\Documents\old\package.json", now - Duration::from_secs(90 * 86_400));
    put(r, r"Users\u\Documents\old\node_modules\x.js", 3000);
    put(r, r"Games\Foo\Logs\a.log", 3000);
    let f = run_at(r, vec![foo_game(r)], now);
    let mut picks = vec![f.removable("Foo")];
    picks.extend(f.rebuildable());
    let p = f.plan(r, &picks);
    let item = |prefix: &str| p.items().iter().find(|i| i.name.starts_with(prefix)).unwrap();
    assert_eq!(item("fresh").recent_days, Some(2));
    assert_eq!(item("old").recent_days, None);
    assert_eq!(item("Foo").recent_days, None);
}

#[test]
fn root_containing_other_location_rejected() {
    // ProgramData\FooThing is the app's data; its Cache holds a project whose node_modules is its own dev-cache location.
    let d = vol();
    let r = d.path();
    put(r, r"ProgramData\FooThing\Cache\c.bin", 3000);
    put(r, r"ProgramData\FooThing\Cache\proj\package.json", 100);
    put(r, r"ProgramData\FooThing\Cache\proj\node_modules\x.js", 3000);
    put(r, r"ProgramData\FooThing\Logs\a.log", 3000);
    let mut a = app("FooThing", None);
    a.kind = AppKind::Program;
    let f = run(r, vec![a]);
    assert!(f.rebuildable().iter().any(|x| x.roots.contains(&f.node(r, r"ProgramData\FooThing\Cache\proj\node_modules"))));
    let p = f.plan(r, &[f.removable("FooThing")]);
    assert_eq!(reason(&p, &r.join(r"ProgramData\FooThing\Cache")), "다른 항목과 겹침");
    assert_eq!(paths(&p), vec![r.join(r"ProgramData\FooThing\Logs")]);
}

#[test]
fn database_logs_not_planned() {
    let d = vol();
    let r = d.path();
    put(r, r"Games\Foo\Local Storage\leveldb\000003.log", 3000);
    put(r, r"Games\Foo\Local Storage\leveldb\MANIFEST-000001", 100);
    put(r, r"Games\Foo\Local Storage\leveldb\CURRENT", 16);
    put(r, r"Games\Foo\esedb\edb00001.log", 3000);
    put(r, r"Games\Foo\esedb\edb.chk", 100);
    put(r, r"Games\Foo\debug.log", 3000);
    let f = run(r, vec![foo_game(r)]);
    let p = f.plan(r, &[f.removable("Foo")]);
    assert_eq!(paths(&p), vec![r.join(r"Games\Foo\debug.log")]);

    // a root whose folder gained a database marker after the scan is judged again
    put(r, r"Games\Foo\CURRENT", 16);
    let p = f.plan(r, &[f.removable("Foo")]);
    assert_eq!(reason(&p, &r.join(r"Games\Foo\debug.log")), "판정이 바뀜");
    assert!(p.roots().is_empty());
}

#[test]
fn cache_folder_holding_database_not_planned() {
    let d = vol();
    let r = d.path();
    for f in ["CURRENT", "MANIFEST-000001", "000003.log", "Cookies"] {
        put(r, &format!(r"Games\Foo\Cache\{f}"), 1000);
    }
    put(r, r"Games\Foo\Cache\GPUCache\data_1", 3000);
    let f = run(r, vec![foo_game(r)]);
    let p = f.plan(r, &[f.removable("Foo")]);
    assert_eq!(paths(&p), vec![r.join(r"Games\Foo\Cache\GPUCache")]);

    // a hand-built pick naming the store folder is rejected too
    let mut s = f.removable("Foo").clone();
    s.roots = vec![f.node(r, r"Games\Foo\Cache")];
    let p = f.plan(r, &[&s]);
    assert_eq!(reason(&p, &r.join(r"Games\Foo\Cache")), "판정이 바뀜");
}

#[test]
fn cache_folder_with_sqlite_not_planned() {
    let d = vol();
    let r = d.path();
    put(r, r"Games\Foo\Cache\cookies.sqlite", 1000);
    put(r, r"Games\Foo\Cache\GPUCache\data_1", 3000);
    put(r, r"Games\Foo\Cache\a.bin", 3000);
    let f = run(r, vec![foo_game(r)]);
    let p = f.plan(r, &[f.removable("Foo")]);
    assert_eq!(paths(&p), vec![r.join(r"Games\Foo\Cache\GPUCache")]);
}

#[test]
fn dev_cache_expected_bytes_exclude_virtual_disk() {
    let d = vol();
    let r = d.path();
    put(r, r"Users\u\AppData\Local\npm-cache\d.vhdx", 100);
    put(r, r"Users\u\AppData\Local\npm-cache\f", 50);
    let fx = run(r, vec![]);
    let v = fx.rebuildable();
    assert_eq!(v.len(), 1);
    let al = |n: &str| fx.s.nodes.iter().find(|x| &*x.name == n).unwrap().allocated;
    let p = fx.plan(r, &[v[0]]);
    assert_eq!(p.roots().len(), 1);
    assert_eq!(p.expected_bytes(), al("f"));
}

/// A5: with Documents in OneDrive, `{documents}\My Games` is forced user data for cleanup too.
#[test]
fn cleanup_refuses_onedrive_my_games() {
    let d = vol();
    let r = d.path();
    put(r, r"Users\u\OneDrive\문서\My Games\Foo\Logs\a.log", 3000);
    put(r, r"Games\Foo\Logs\b.log", 3000);
    let f = run(r, vec![foo_game(r)]);
    let mut s = f.removable("Foo").clone();
    // the plan root is offered as if attribution had put it in Foo's location
    s.roots.push(f.node(r, r"Users\u\OneDrive\문서\My Games\Foo\Logs"));
    let docs = r.join(r"Users\u\OneDrive\문서");
    let mut a = f.a.clone();
    let foo = a.owners.iter_mut().find(|o| o.name == "Foo").unwrap();
    let mut extra = foo.locations[0].clone();
    extra.node = f.node(r, r"Users\u\OneDrive\문서\My Games\Foo");
    foo.locations.push(extra);
    let c = CleanupContext { documents: Some(docs.clone()), ..ctx(r) };
    let p = plan(&f.s, &a, &[&s], &c);
    assert_eq!(reason(&p, &docs.join(r"My Games\Foo\Logs")), "보호 영역");
    assert_eq!(paths(&p), vec![r.join(r"Games\Foo\Logs")]);
    // without the known folder the same root would have passed: the guard is what stops it
    let p0 = plan(&f.s, &a, &[&s], &ctx(r));
    assert!(paths(&p0).contains(&docs.join(r"My Games\Foo\Logs")), "{:?}", p0.rejected());
}
