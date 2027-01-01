use disk_god_core::attribution::inventory::{AppKind, InstalledApp, Inventory};
use disk_god_core::attribution::*;
use disk_god_core::scan::*;
use disk_god_core::suggest::*;
use std::fs;
use std::path::Path;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const DAY: u64 = 86_400;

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
    d
}

fn run(root: &Path, apps: Vec<InstalledApp>) -> (Scan, Attribution) {
    let s = scan(root, &|_| {}).unwrap();
    let inv = Inventory { apps, warnings: vec![] };
    let a = attribute(&s, &inv, &Context::for_volume(root));
    (s, a)
}

fn ago(now: SystemTime, days: u64) -> SystemTime {
    now - Duration::from_secs(days * DAY)
}

fn filetime(t: SystemTime) -> u64 {
    (t.duration_since(UNIX_EPOCH).unwrap().as_secs() + 11_644_473_600) * 10_000_000
}

fn alloc(s: &Scan, name: &str) -> u64 {
    s.nodes.iter().find(|n| &*n.name == name).unwrap_or_else(|| panic!("no node {name}")).allocated
}

fn rebuildable(v: &[Suggestion]) -> Vec<&Suggestion> {
    v.iter().filter(|s| matches!(s.kind, SuggestKind::Rebuildable { .. })).collect()
}

fn idle(s: &Suggestion) -> Option<u64> {
    match s.kind {
        SuggestKind::Rebuildable { idle_days, .. } => idle_days,
        _ => panic!("not rebuildable"),
    }
}

#[test]
fn removable_only_for_apps() {
    let d = vol();
    put(d.path(), r"Games\Foo\Logs\a.log", 3000);
    put(d.path(), r"Users\u\AppData\Local\Ghost\cache\c", 2000);
    let foo = InstalledApp {
        name: "Foo".into(),
        publisher: None,
        kind: AppKind::Game,
        source: "Steam 설치 정보",
        install_path: Some(d.path().join(r"Games\Foo")),
        last_played: None,
        steam_appid: None,
        playtime_min: None,
        uninstall: None,
        uninstall_key: None,
        version: None,
    };
    let (s, a) = run(d.path(), vec![foo]);
    let v = suggest(&s, &a, &Default::default(), SystemTime::now());
    let rem: Vec<_> = v.iter().filter(|x| matches!(x.kind, SuggestKind::Removable { .. })).collect();
    assert_eq!(rem.len(), 1);
    assert_eq!(rem[0].name, "Foo");
    assert!(rem[0].counted);
    match &rem[0].kind {
        SuggestKind::Removable { reasons } => assert_eq!(reasons, &vec![("로그", alloc(&s, "a.log"))]),
        _ => unreachable!(),
    }
    assert_eq!(rem[0].bytes, alloc(&s, "a.log"));
}

#[test]
fn project_idle_skips_cache_and_vcs() {
    let d = vol();
    let now = SystemTime::now();
    put_at(d.path(), r"Users\u\Documents\p\Cargo.toml", ago(now, 60));
    put_at(d.path(), r"Users\u\Documents\p\.git\index", now);
    put_at(d.path(), r"Users\u\Documents\p\target\x", now);
    let (s, a) = run(d.path(), vec![]);
    let v = suggest(&s, &a, &Default::default(), now);
    let r = rebuildable(&v);
    assert_eq!(r.len(), 1);
    assert_eq!(idle(r[0]), Some(60));
    assert!(r[0].counted);
    assert!(matches!(r[0].kind, SuggestKind::Rebuildable { project: true, .. }));
}

#[test]
fn project_idle_skips_other_tools_caches() {
    let d = vol();
    let now = SystemTime::now();
    put_at(d.path(), r"Users\u\Documents\p\Cargo.toml", ago(now, 60));
    put_at(d.path(), r"Users\u\Documents\p\package.json", ago(now, 60));
    put_at(d.path(), r"Users\u\Documents\p\node_modules\x", now);
    put_at(d.path(), r"Users\u\Documents\p\target\y", now);
    let (s, a) = run(d.path(), vec![]);
    let v = suggest(&s, &a, &Default::default(), now);
    let r = rebuildable(&v);
    assert_eq!(r.len(), 2);
    assert!(r.iter().all(|x| idle(x) == Some(60) && x.counted));
}

#[test]
fn recent_project_counted_and_marked() {
    let d = vol();
    let now = SystemTime::now();
    put_at(d.path(), r"Users\u\Documents\p\Cargo.toml", ago(now, 3));
    put_at(d.path(), r"Users\u\Documents\p\src\main.rs", ago(now, 3));
    put(d.path(), r"Users\u\Documents\p\target\x", 100);
    let (s, a) = run(d.path(), vec![]);
    let v = suggest(&s, &a, &Default::default(), now);
    let r = rebuildable(&v);
    assert_eq!(r.len(), 1);
    assert_eq!(idle(r[0]), Some(3));
    assert!(r[0].counted && r[0].recent);
}

#[test]
fn global_cache_per_location_uses_dir_times() {
    let d = vol();
    let now = SystemTime::now();
    put_at(d.path(), r"Users\u\AppData\Local\npm-cache\f", UNIX_EPOCH + Duration::from_secs(480_000_000));
    let (mut s, a) = run(d.path(), vec![]);
    let id = s.nodes.iter().position(|n| &*n.name == "npm-cache").unwrap();
    s.nodes[id].modified = filetime(ago(now, 40));
    let v = suggest(&s, &a, &Default::default(), now);
    let r = rebuildable(&v);
    assert_eq!(r.len(), 1);
    assert_eq!(idle(r[0]), Some(40));
    assert!(r[0].counted);
    assert!(matches!(r[0].kind, SuggestKind::Rebuildable { project: false, .. }));
    assert!(r[0].key.starts_with("dev-loc:"));
    assert_eq!(r[0].node as usize, id);
}

#[test]
fn unknown_dates_counted_not_recent() {
    let d = vol();
    put(d.path(), r"Users\u\Documents\p\Cargo.toml", 100);
    put(d.path(), r"Users\u\Documents\p\target\x", 100);
    let (mut s, a) = run(d.path(), vec![]);
    for n in &mut s.nodes {
        n.modified = 0;
    }
    let v = suggest(&s, &a, &Default::default(), SystemTime::now());
    let r = rebuildable(&v);
    assert_eq!(r.len(), 1);
    assert_eq!(idle(r[0]), None);
    assert!(r[0].counted && !r[0].recent);
}

#[test]
fn future_mtime_is_recent() {
    let d = vol();
    let now = SystemTime::now();
    put_at(d.path(), r"Users\u\Documents\p\Cargo.toml", now + Duration::from_secs(10 * DAY));
    put(d.path(), r"Users\u\Documents\p\target\x", 100);
    let (s, a) = run(d.path(), vec![]);
    let v = suggest(&s, &a, &Default::default(), now);
    let r = rebuildable(&v);
    assert_eq!(idle(r[0]), Some(0));
    assert!(r[0].counted && r[0].recent);
}

#[test]
fn huge_filetime_does_not_panic() {
    let _ = filetime_to_system(u64::MAX); // must not panic (None or Some both fine)
}

#[test]
fn settings_from_system_items() {
    let d = vol();
    put(d.path(), "hiberfil.sys", 5000);
    put(d.path(), "pagefile.sys", 6000);
    let (mut s, a) = run(d.path(), vec![]);
    s.is_volume_root = true;
    let v = suggest(&s, &a, &Default::default(), SystemTime::now());
    let st: Vec<_> = v.iter().filter(|x| matches!(x.kind, SuggestKind::Setting { .. })).collect();
    assert_eq!(st.len(), 2);
    let hib = st.iter().find(|x| x.name == "최대 절전 파일").unwrap();
    let pag = st.iter().find(|x| x.name == "페이징 파일").unwrap();
    assert!(hib.counted && !pag.counted);
    assert!(hib.bytes > 0);
}

#[test]
fn folder_scan_has_no_settings() {
    let d = vol();
    put(d.path(), "hiberfil.sys", 5000);
    let (s, a) = run(d.path(), vec![]);
    assert!(!s.is_volume_root);
    let v = suggest(&s, &a, &Default::default(), SystemTime::now());
    assert!(v.iter().all(|x| !matches!(x.kind, SuggestKind::Setting { .. })));
}

// ---- ④ stale / unknown / ⑤ notice ----
use disk_god_core::usage::{OwnerUsage, UsageSource};
use disk_god_core::volume::VolumeInfo;
use std::collections::HashMap;

const GIB: u64 = 1 << 30;

fn app(name: &str, kind: AppKind, source: &'static str) -> InstalledApp {
    InstalledApp {
        name: name.into(),
        publisher: None,
        kind,
        source,
        install_path: Some(Path::new("Games").join(name)), // fixed up in `setup`
        last_played: None,
        steam_appid: None,
        playtime_min: None,
        uninstall: None,
        uninstall_key: None,
        version: None,
    }
}

/// One owner named `name` (files under Games\name), usage as given, bytes forced to `bytes`.
fn setup(name: &str, kind: AppKind, source: &'static str, bytes: u64, usage: Option<OwnerUsage>, now: SystemTime) -> Vec<Suggestion> {
    let d = vol();
    put(d.path(), &format!(r"Games\{name}\a.bin"), 100);
    let mut a0 = app(name, kind, source);
    a0.install_path = Some(d.path().join("Games").join(name));
    let (mut s, mut a) = run(d.path(), vec![a0]);
    s.is_volume_root = true;
    s.volume = VolumeInfo { total: 1000 * GIB, free: 0, cluster_size: 4096 }; // used = 1000 GiB
    let o = a.owners.iter_mut().find(|o| o.name == name).unwrap();
    o.bytes = bytes;
    let map: HashMap<_, _> = usage.map(|u| (o.id, u)).into_iter().collect();
    suggest(&s, &a, &map, now)
}

fn used_at(now: SystemTime, days: u64, src: UsageSource) -> Option<OwnerUsage> {
    Some(OwnerUsage { last: Some((ago(now, days), src)), ..Default::default() })
}

fn stale(v: &[Suggestion]) -> Vec<&Suggestion> {
    v.iter().filter(|x| matches!(x.kind, SuggestKind::Stale { .. })).collect()
}

const STEAM: &str = "Steam 설치 정보";
const REG: &str = "Windows 설치 목록";

#[test]
fn stale_at_90_days_not_89() {
    let now = SystemTime::now();
    assert_eq!(stale(&setup("Foo", AppKind::Game, STEAM, GIB, used_at(now, 90, UsageSource::GameBar), now)).len(), 1);
    assert!(stale(&setup("Foo", AppKind::Game, STEAM, GIB, used_at(now, 89, UsageSource::GameBar), now)).is_empty());
}

#[test]
fn steam_never_is_stale() {
    let now = SystemTime::now();
    let u = OwnerUsage { steam_never: true, playtime_min: Some(0), ..Default::default() };
    let v = setup("Foo", AppKind::Game, STEAM, 5, Some(u), now);
    let s = stale(&v);
    assert_eq!(s.len(), 1);
    match &s[0].kind {
        SuggestKind::Stale { days: None, never: true, relaunch: Some("Steam"), playtime_min: Some(0), .. } => {}
        k => panic!("{k:?}"),
    }
}

#[test]
fn stale_key_separate_from_removable() {
    let now = SystemTime::now();
    let v = setup("Foo", AppKind::Game, STEAM, GIB, used_at(now, 200, UsageSource::Steam), now);
    let s = stale(&v)[0];
    assert!(s.key.starts_with("stale:"));
    assert!(s.key.starts_with("stale:app:")); // 0.4.0 dismissed key is the bare owner key
    assert!(!s.counted);
}

#[test]
fn relaunch_only_for_launchers() {
    let now = SystemTime::now();
    let r = |src| match &stale(&setup("Foo", AppKind::Game, src, GIB, used_at(now, 100, UsageSource::GameBar), now))[0].kind {
        SuggestKind::Stale { relaunch, .. } => *relaunch,
        _ => unreachable!(),
    };
    assert_eq!(r(STEAM), Some("Steam"));
    assert_eq!(r("Riot 설치 정보"), Some("Riot"));
    assert_eq!(r("Xbox 게임 폴더"), Some("Xbox"));
    assert_eq!(r(REG), None);
}

#[test]
fn start_menu_only_flag() {
    let now = SystemTime::now();
    let f = |kind, src| match &stale(&setup("Foo", kind, REG, GIB, used_at(now, 100, src), now))[0].kind {
        SuggestKind::Stale { start_menu_only, .. } => *start_menu_only,
        _ => unreachable!(),
    };
    assert!(f(AppKind::Program, UsageSource::StartMenu));
    assert!(!f(AppKind::Game, UsageSource::StartMenu));
    assert!(!f(AppKind::Program, UsageSource::GameBar));
}

#[test]
fn unknown_needs_1gib_and_no_records() {
    let now = SystemTime::now();
    let unk = |v: &[Suggestion]| v.iter().filter(|x| matches!(x.kind, SuggestKind::Unknown)).count();
    let v = setup("Foo", AppKind::Game, STEAM, GIB, None, now);
    assert_eq!(unk(&v), 1);
    assert!(v.iter().find(|x| matches!(x.kind, SuggestKind::Unknown)).unwrap().key.starts_with("unknown:"));
    assert_eq!(unk(&setup("Foo", AppKind::Game, STEAM, GIB - 1, None, now)), 0);
    assert_eq!(unk(&setup("Foo", AppKind::Game, STEAM, GIB, used_at(now, 1, UsageSource::Steam), now)), 0);
    // playtime only (LastPlayed reset, not steam_never): no usage date, so unknown
    let pt = Some(OwnerUsage { playtime_min: Some(300), ..Default::default() });
    assert_eq!(unk(&setup("Foo", AppKind::Game, STEAM, GIB, pt, now)), 1);
}

#[test]
fn notice_share_and_recent_boundaries() {
    let now = SystemTime::now();
    let notice = |bytes: u64, days: u64| {
        setup("Foo", AppKind::Game, STEAM, bytes, used_at(now, days, UsageSource::Steam), now)
            .into_iter()
            .filter(|x| matches!(x.kind, SuggestKind::Notice { .. }))
            .collect::<Vec<_>>()
    };
    let used = 1000 * GIB;
    assert!(notice(used / 20 - 1, 1).is_empty()); // just under 5%
    let n = notice(used / 20, 1);
    assert_eq!(n.len(), 1);
    assert!(n[0].key.starts_with("notice:") && !n[0].counted);
    match n[0].kind {
        SuggestKind::Notice { share, days: 1, source: UsageSource::Steam } => assert!((share - 0.05).abs() < 1e-9),
        ref k => panic!("{k:?}"),
    }
    assert_eq!(notice(used / 20, 29).len(), 1);
    assert!(notice(used / 20, 30).is_empty());
}

#[test]
fn notice_not_on_folder_scan() {
    let now = SystemTime::now();
    let d = vol();
    put(d.path(), r"Games\Foo\a.bin", 100);
    let mut a0 = app("Foo", AppKind::Game, STEAM);
    a0.install_path = Some(d.path().join(r"Games\Foo"));
    let (mut s, mut a) = run(d.path(), vec![a0]);
    s.volume = VolumeInfo { total: 1000, free: 0, cluster_size: 4096 };
    let o = a.owners.iter_mut().find(|o| o.name == "Foo").unwrap();
    o.bytes = 900;
    let map: HashMap<_, _> = [(o.id, used_at(now, 1, UsageSource::Steam).unwrap())].into();
    assert!(!s.is_volume_root);
    assert!(suggest(&s, &a, &map, now).iter().all(|x| !matches!(x.kind, SuggestKind::Notice { .. })));
}

#[test]
fn ineligible_never_in_stale_unknown_notice() {
    let now = SystemTime::now();
    // excluded by name ([usage] exclude_contains "nvidia")
    for u in [None, used_at(now, 100, UsageSource::Steam), used_at(now, 1, UsageSource::Steam)] {
        let v = setup("NVIDIA Stuff", AppKind::Game, STEAM, 900 * GIB, u, now);
        assert!(v.iter().all(|x| !matches!(x.kind, SuggestKind::Stale { .. } | SuggestKind::Unknown | SuggestKind::Notice { .. })));
    }
}

#[test]
fn stale_unknown_notice_not_counted() {
    let now = SystemTime::now();
    let mut all = setup("Foo", AppKind::Game, STEAM, 900 * GIB, None, now);
    all.extend(setup("Foo", AppKind::Game, STEAM, 900 * GIB, used_at(now, 100, UsageSource::Steam), now));
    all.extend(setup("Foo", AppKind::Game, STEAM, 900 * GIB, used_at(now, 1, UsageSource::Steam), now));
    let new: Vec<_> = all.iter().filter(|x| matches!(x.kind, SuggestKind::Stale { .. } | SuggestKind::Unknown | SuggestKind::Notice { .. })).collect();
    assert_eq!(new.len(), 3);
    assert!(new.iter().all(|x| !x.counted));
}

fn other(v: &[Suggestion]) -> Vec<&Suggestion> {
    v.iter().filter(|x| matches!(x.kind, SuggestKind::Other { .. })).collect()
}

#[test]
fn other_is_eligible_owners_in_no_group() {
    let now = SystemTime::now();
    let mb = 1 << 20;
    // recently used 500 MB program: not stale / unknown (<1 GiB) / notice (<5%)
    let v = setup("Foo", AppKind::Program, REG, 500 * mb, used_at(now, 3, UsageSource::StartMenu), now);
    let o = other(&v);
    assert_eq!(o.len(), 1);
    assert!(o[0].key.starts_with("other:app:") && !o[0].counted && o[0].owner.is_some());
    assert_eq!(o[0].last_used, Some(ago(now, 3)));
    match o[0].kind {
        SuggestKind::Other { days: Some(3), source: Some(UsageSource::StartMenu) } => {}
        ref k => panic!("{k:?}"),
    }
    // no usage record and small: still listed, no date
    let v = setup("Foo", AppKind::Game, STEAM, 5, None, now);
    assert!(matches!(other(&v)[0].kind, SuggestKind::Other { days: None, source: None }));
}

#[test]
fn other_excludes_owners_in_stale_unknown_notice_and_ineligible() {
    let now = SystemTime::now();
    for (bytes, u) in [(GIB, None), (GIB, used_at(now, 100, UsageSource::Steam)), (900 * GIB, used_at(now, 1, UsageSource::Steam))] {
        assert!(other(&setup("Foo", AppKind::Game, STEAM, bytes, u, now)).is_empty());
    }
    let never = OwnerUsage { steam_never: true, ..Default::default() };
    assert!(other(&setup("Foo", AppKind::Game, STEAM, 5, Some(never), now)).is_empty());
    for name in ["NVIDIA Stuff", "diskgod"] {
        assert!(other(&setup(name, AppKind::Game, STEAM, 5, None, now)).is_empty());
    }
}

#[test]
fn other_sorted_by_size_desc() {
    let now = SystemTime::now();
    let d = vol();
    let mut apps = vec![];
    for n in ["Aa", "Bb", "Cc"] {
        put(d.path(), &format!(r"Games\{n}\a.bin"), 100);
        let mut a0 = app(n, AppKind::Game, STEAM);
        a0.install_path = Some(d.path().join("Games").join(n));
        apps.push(a0);
    }
    let (mut s, mut a) = run(d.path(), apps);
    s.is_volume_root = true;
    s.volume = VolumeInfo { total: 1000 * GIB, free: 0, cluster_size: 4096 };
    for (n, b) in [("Aa", 10), ("Bb", 30), ("Cc", 20)] {
        a.owners.iter_mut().find(|o| o.name == n).unwrap().bytes = b;
    }
    let v = suggest(&s, &a, &Default::default(), now);
    let names: Vec<_> = other(&v).iter().map(|x| x.name.as_str()).collect();
    assert_eq!(names, ["Bb", "Cc", "Aa"]);
}

fn node_id(s: &Scan, name: &str) -> NodeId {
    s.nodes.iter().position(|n| &*n.name == name).unwrap_or_else(|| panic!("no node {name}")) as NodeId
}

fn gate(x: &Suggestion) -> (bool, Option<&'static str>) {
    match x.kind {
        SuggestKind::Rebuildable { deletable, blocked, .. } => (deletable, blocked),
        _ => panic!("not rebuildable"),
    }
}

#[test]
fn gradle_rustup_venv_not_deletable() {
    let d = vol();
    put(d.path(), r"Users\u\Documents\g\.gradle\x", 100);
    put(d.path(), r"Users\u\.rustup\toolchains\x", 100);
    put(d.path(), r"Users\u\Documents\v1\.venv\pyvenv.cfg", 100);
    put(d.path(), r"Users\u\Documents\v2\venv\pyvenv.cfg", 100);
    put(d.path(), r"Users\u\Documents\n\node_modules\x", 100);
    let (s, a) = run(d.path(), vec![]);
    let v = suggest(&s, &a, &Default::default(), SystemTime::now());
    let r = rebuildable(&v);
    let by = |tool: &str| r.iter().filter(|x| matches!(x.kind, SuggestKind::Rebuildable { tool: t, .. } if t == tool)).map(|x| gate(x)).collect::<Vec<_>>();
    assert_eq!(by("Gradle 캐시"), vec![(false, Some("설정·인증 파일(gradle.properties)이 함께 있어 직접 정리해 주세요"))]);
    assert_eq!(by("Rust 툴체인(rustup)"), vec![(false, Some("지우면 Rust를 다시 설치해야 합니다"))]);
    assert_eq!(by("Python 가상환경"), vec![(false, Some("직접 설치한 패키지는 다시 만들어지지 않습니다")); 2]);
    assert_eq!(by("Node 패키지(node_modules)"), vec![(true, None)]);
}

#[test]
fn suggestion_roots_filled() {
    let d = vol();
    put(d.path(), r"Games\Foo\Logs\a.log", 1000);
    put(d.path(), r"Games\Foo\x.dmp", 1000);
    put(d.path(), r"Games\Foo\main.pak", 1000);
    put(d.path(), r"Users\u\Documents\p\package.json", 100);
    put(d.path(), r"Users\u\Documents\p\node_modules\x", 100);
    put(d.path(), r"Users\u\Documents\p\sub\node_modules\y", 100);
    let foo = app("Foo", AppKind::Game, "Steam 설치 정보");
    let foo = InstalledApp { install_path: Some(d.path().join(r"Games\Foo")), ..foo };
    let (s, a) = run(d.path(), vec![foo]);
    let v = suggest(&s, &a, &Default::default(), SystemTime::now());
    let set = |x: &Suggestion| x.roots.iter().copied().collect::<std::collections::HashSet<_>>();
    let rem = v.iter().find(|x| matches!(x.kind, SuggestKind::Removable { .. })).unwrap();
    assert_eq!(set(rem), [node_id(&s, "Logs"), node_id(&s, "x.dmp")].into());
    let r = rebuildable(&v);
    assert_eq!(r.len(), 1);
    let nm: std::collections::HashSet<NodeId> = s.nodes.iter().enumerate().filter(|(_, n)| &*n.name == "node_modules").map(|(i, _)| i as NodeId).collect();
    assert_eq!(nm.len(), 2);
    assert_eq!(set(r[0]), nm);
    assert!(v.iter().filter(|x| !matches!(x.kind, SuggestKind::Removable { .. } | SuggestKind::Rebuildable { .. })).all(|x| x.roots.is_empty()));
}

#[test]
fn blocked_dev_cache_never_counted() {
    let d = vol();
    let now = SystemTime::now();
    put_at(d.path(), r"Users\u\Documents\v\pyproject.toml", ago(now, 90));
    put_at(d.path(), r"Users\u\Documents\v\.venv\pyvenv.cfg", ago(now, 90));
    put_at(d.path(), r"Users\u\Documents\n\package.json", ago(now, 90));
    put_at(d.path(), r"Users\u\Documents\n\node_modules\x", ago(now, 90));
    let (s, a) = run(d.path(), vec![]);
    let v = suggest(&s, &a, &Default::default(), now);
    let r = rebuildable(&v);
    assert_eq!(r.len(), 2);
    for x in r {
        assert!(idle(x).is_some_and(|n| n >= 30));
        assert_eq!(x.counted, gate(x).0, "{}", x.name);
    }
}

/// 되찾을 수 있음 counts a recent deletable cache and leaves out a blocked one, recent or not.
#[test]
fn counted_includes_recent_excludes_blocked() {
    let d = vol();
    let now = SystemTime::now();
    put_at(d.path(), r"Users\u\Documents\v\pyproject.toml", ago(now, 2));
    put_at(d.path(), r"Users\u\Documents\v\.venv\pyvenv.cfg", ago(now, 2));
    put_at(d.path(), r"Users\u\Documents\n\package.json", ago(now, 2));
    put_at(d.path(), r"Users\u\Documents\n\node_modules\x", ago(now, 2));
    put_at(d.path(), r"Users\u\Documents\o\package.json", ago(now, 29));
    put_at(d.path(), r"Users\u\Documents\o\node_modules\x", ago(now, 29));
    put_at(d.path(), r"Users\u\Documents\q\package.json", ago(now, 30));
    put_at(d.path(), r"Users\u\Documents\q\node_modules\x", ago(now, 30));
    let (s, a) = run(d.path(), vec![]);
    let v = suggest(&s, &a, &Default::default(), now);
    let r = rebuildable(&v);
    assert_eq!(r.len(), 4);
    for x in &r {
        let (deletable, _) = gate(x);
        assert_eq!(x.counted, deletable, "{}", x.name);
        assert_eq!(x.recent, idle(x).unwrap() < 30, "{}", x.name); // 30 = idle_days in rules
    }
    assert!(r.iter().any(|x| x.recent && !x.counted), "a recent blocked row");
    assert!(r.iter().any(|x| x.recent && x.counted), "a recent deletable row");
}

#[test]
fn dev_cache_suggestion_bytes_exclude_virtual_disk() {
    let d = vol();
    let now = SystemTime::now();
    put_at(d.path(), r"Users\u\AppData\Local\npm-cache\f", ago(now, 90));
    put(d.path(), r"Users\u\AppData\Local\npm-cache\d.vhdx", 100);
    let (mut s, a) = run(d.path(), vec![]);
    let id = s.nodes.iter().position(|n| &*n.name == "npm-cache").unwrap();
    s.nodes[id].modified = filetime(ago(now, 90));
    let v = suggest(&s, &a, &Default::default(), now);
    let r = rebuildable(&v);
    assert_eq!(r.len(), 1);
    assert!(r[0].counted);
    assert_eq!(r[0].bytes, alloc(&s, "f"));
    assert_eq!(v.iter().filter(|x| x.counted).map(|x| x.bytes).sum::<u64>(), alloc(&s, "f"));
}

#[test]
fn dev_cache_of_only_virtual_disk_has_no_card() {
    let d = vol();
    put(d.path(), r"Users\u\AppData\Local\npm-cache\d.vhdx", 100);
    let (s, a) = run(d.path(), vec![]);
    let v = suggest(&s, &a, &Default::default(), SystemTime::now());
    assert!(rebuildable(&v).is_empty());
}
