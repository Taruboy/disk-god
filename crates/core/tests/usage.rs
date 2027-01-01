use disk_god_core::attribution::inventory::{AppKind, InstalledApp, Inventory};
use disk_god_core::attribution::*;
use disk_god_core::scan::*;
use disk_god_core::usage::*;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

fn put(root: &Path, rel: &str) {
    let p = root.join(rel);
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    fs::write(p, vec![7u8; 100]).unwrap();
}

fn app(name: &str, kind: AppKind, source: &'static str, path: PathBuf) -> InstalledApp {
    InstalledApp {
        name: name.into(),
        publisher: None,
        kind,
        source,
        install_path: Some(path),
        last_played: None,
        steam_appid: None,
        playtime_min: None,
        uninstall: None,
        uninstall_key: None,
        version: None,
    }
}

fn run(root: &Path, apps: Vec<InstalledApp>) -> (Scan, Attribution) {
    fs::create_dir_all(root.join(r"Users\u")).unwrap();
    let s = scan(root, &|_| {}).unwrap();
    let a = attribute(&s, &Inventory { apps, warnings: vec![] }, &Context::for_volume(root));
    (s, a)
}

fn id(a: &Attribution, name: &str) -> OwnerId {
    a.owners.iter().find(|o| o.name == name).unwrap_or_else(|| panic!("no owner {name}")).id
}

fn t(secs: u64) -> SystemTime {
    SystemTime::UNIX_EPOCH + Duration::from_secs(secs)
}

fn exe(src: UsageSource, secs: u64, p: PathBuf) -> RawRecord {
    RawRecord { source: src, when: t(secs), target: RawTarget::Exe(p) }
}

fn lnk(secs: u64, n: &str) -> RawRecord {
    RawRecord { source: UsageSource::StartMenu, when: t(secs), target: RawTarget::Shortcut(n.into()) }
}

const NOW: u64 = 2_000_000_000;

#[test]
fn exe_inside_install_dir_attaches() {
    let d = tempfile::tempdir().unwrap();
    put(d.path(), r"Games\Foo\bin\foo.exe");
    let (s, a) = run(d.path(), vec![app("Foo", AppKind::Game, "Steam 설치 정보", d.path().join(r"Games\Foo"))]);
    let u = attach(&s, &a, &[exe(UsageSource::GameBar, 1000, d.path().join(r"GAMES\foo\bin\FOO.exe"))], t(NOW));
    let u = &u[&id(&a, "Foo")];
    assert_eq!(u.last, Some((t(1000), UsageSource::GameBar)));
    assert_eq!(u.records[0].why, "실행 파일 경로가 이 주인 폴더 안");
}

#[test]
fn longest_prefix_wins() {
    let d = tempfile::tempdir().unwrap();
    put(d.path(), r"Steam\steam.exe");
    put(d.path(), r"Steam\steamapps\common\X\x.exe");
    let apps = vec![
        app("Steam", AppKind::Program, "Windows 설치 목록", d.path().join("Steam")),
        app("X", AppKind::Game, "Steam 설치 정보", d.path().join(r"Steam\steamapps\common\X")),
    ];
    let (s, a) = run(d.path(), apps);
    let u = attach(&s, &a, &[exe(UsageSource::GameBar, 5, d.path().join(r"Steam\steamapps\common\X\x.exe"))], t(NOW));
    assert!(u.contains_key(&id(&a, "X")));
    assert!(!u.contains_key(&id(&a, "Steam")));
}

#[test]
fn prefix_respects_separator() {
    let d = tempfile::tempdir().unwrap();
    put(d.path(), r"Games\Foo\a.exe");
    put(d.path(), r"Games\Foo2\b.exe");
    let (s, a) = run(d.path(), vec![app("Foo", AppKind::Game, "Steam 설치 정보", d.path().join(r"Games\Foo"))]);
    let u = attach(&s, &a, &[exe(UsageSource::GameBar, 5, d.path().join(r"Games\Foo2\b.exe"))], t(NOW));
    assert!(u.is_empty());
}

#[test]
fn record_outside_owners_is_dropped() {
    let d = tempfile::tempdir().unwrap();
    put(d.path(), r"Games\Foo\a.exe");
    let (s, a) = run(d.path(), vec![app("Foo", AppKind::Game, "Steam 설치 정보", d.path().join(r"Games\Foo"))]);
    let u = attach(&s, &a, &[exe(UsageSource::GameBar, 5, d.path().join(r"Games\Gone\a.exe"))], t(NOW));
    assert!(u.is_empty());
}

#[test]
fn deleted_game_record_not_attached_to_launcher() {
    let d = tempfile::tempdir().unwrap();
    put(d.path(), r"Steam\steam.exe");
    fs::create_dir_all(d.path().join(r"Steam\steamapps\common")).unwrap();
    let (s, a) = run(d.path(), vec![app("Steam", AppKind::Program, "Windows 설치 목록", d.path().join("Steam"))]);
    let u = attach(&s, &a, &[exe(UsageSource::GameBar, 5, d.path().join(r"Steam\steamapps\common\Gone\x.exe"))], t(NOW));
    assert!(u.is_empty());
}

#[test]
fn lnk_name_exact_only() {
    let d = tempfile::tempdir().unwrap();
    put(d.path(), r"Apps\Unity\u.exe");
    put(d.path(), r"Riot\LoL\l.exe");
    let apps = vec![
        app("Unity", AppKind::Program, "Windows 설치 목록", d.path().join(r"Apps\Unity")),
        app("League of Legends", AppKind::Game, "Riot 설치 정보", d.path().join(r"Riot\LoL")),
    ];
    let (s, a) = run(d.path(), apps);
    let u = attach(&s, &a, &[lnk(10, "Unity Hub"), lnk(20, "League of Legends")], t(NOW));
    assert!(!u.contains_key(&id(&a, "Unity")));
    let l = &u[&id(&a, "League of Legends")];
    assert_eq!(l.records[0].source, UsageSource::StartMenu);
    assert_eq!(l.records[0].why, "바로가기 이름 일치: League of Legends");
}

#[test]
fn newest_record_wins_and_records_sorted() {
    let d = tempfile::tempdir().unwrap();
    put(d.path(), r"Games\Foo\a.exe");
    let (s, a) = run(d.path(), vec![app("Foo", AppKind::Game, "Steam 설치 정보", d.path().join(r"Games\Foo"))]);
    let p = d.path().join(r"Games\Foo\a.exe");
    let raw = [exe(UsageSource::GameBar, 100, p.clone()), exe(UsageSource::StartMenu, 300, p.clone()), exe(UsageSource::GameBar, 200, p)];
    let u = &attach(&s, &a, &raw, t(NOW))[&id(&a, "Foo")];
    assert_eq!(u.last, Some((t(300), UsageSource::StartMenu)));
    let w: Vec<_> = u.records.iter().map(|r| r.when).collect();
    assert_eq!(w, vec![t(300), t(200), t(100)]);
}

#[test]
fn steam_never_only_without_other_records() {
    let d = tempfile::tempdir().unwrap();
    put(d.path(), r"S\A\a.exe");
    put(d.path(), r"S\B\b.exe");
    put(d.path(), r"S\C\c.exe");
    let mut a1 = app("A", AppKind::Game, "Steam 설치 정보", d.path().join(r"S\A"));
    a1.steam_appid = Some(1);
    a1.playtime_min = Some(0);
    let mut b = app("B", AppKind::Game, "Steam 설치 정보", d.path().join(r"S\B"));
    b.steam_appid = Some(2);
    let mut c = app("C", AppKind::Game, "Steam 설치 정보", d.path().join(r"S\C"));
    c.steam_appid = Some(3);
    c.last_played = Some(t(500));
    put(d.path(), r"S\D\d.exe");
    let mut dd = app("D", AppKind::Game, "Steam 설치 정보", d.path().join(r"S\D"));
    dd.steam_appid = Some(4);
    dd.playtime_min = Some(300); // LastPlayed reset but has playtime: not "never"
    let (s, a) = run(d.path(), vec![a1, b, c, dd]);
    let raw = [exe(UsageSource::GameBar, 700, d.path().join(r"S\B\b.exe"))];
    let u = attach(&s, &a, &raw, t(NOW));
    let ua = &u[&id(&a, "A")];
    assert!(ua.steam_never && ua.last.is_none() && ua.playtime_min == Some(0));
    let ud = &u[&id(&a, "D")];
    assert!(!ud.steam_never && ud.last.is_none() && ud.playtime_min == Some(300));
    assert!(!u[&id(&a, "B")].steam_never);
    let uc = &u[&id(&a, "C")];
    assert!(!uc.steam_never);
    assert_eq!(uc.last, Some((t(500), UsageSource::Steam)));
    assert_eq!(uc.records[0].why, "Steam 기록");
}

#[test]
fn future_date_clamped() {
    let d = tempfile::tempdir().unwrap();
    put(d.path(), r"Games\Foo\a.exe");
    let (s, a) = run(d.path(), vec![app("Foo", AppKind::Game, "Steam 설치 정보", d.path().join(r"Games\Foo"))]);
    let u = attach(&s, &a, &[exe(UsageSource::GameBar, NOW + 99999, d.path().join(r"Games\Foo\a.exe"))], t(NOW));
    assert_eq!(u[&id(&a, "Foo")].last, Some((t(NOW), UsageSource::GameBar)));
}

#[test]
fn pub_owner_never_dated() {
    let d = tempfile::tempdir().unwrap();
    put(d.path(), r"ProgramData\Riot Games\Metadata\m.bin");
    put(d.path(), r"ProgramData\Riot Games\VALORANT\v.bin");
    let mut a1 = app("VALORANT", AppKind::Game, "Riot 설치 정보", d.path().join("x"));
    let mut a2 = app("League of Legends", AppKind::Game, "Riot 설치 정보", d.path().join("y"));
    a1.publisher = Some("Riot Games, Inc.".into());
    a2.publisher = Some("Riot Games".into());
    a1.install_path = None;
    a2.install_path = None;
    let (s, a) = run(d.path(), vec![a1, a2]);
    let pubo = a.owners.iter().find(|o| o.key.starts_with("pub:")).expect("pub owner");
    let raw = [exe(UsageSource::GameBar, 5, d.path().join(r"ProgramData\Riot Games\Metadata\x.exe")), lnk(6, "Riot Games 공용 데이터")];
    assert!(!attach(&s, &a, &raw, t(NOW)).contains_key(&pubo.id));
}

#[test]
fn eligible_rules() {
    let d = tempfile::tempdir().unwrap();
    for n in ["G", "P", "NVIDIA App", "Steam", "Steam Deck Tools"] {
        put(d.path(), &format!(r"Apps\{n}\a.exe"));
    }
    let mk = |n: &str, k| app(n, k, "Windows 설치 목록", d.path().join(format!(r"Apps\{n}")));
    let apps = vec![
        mk("G", AppKind::Game),
        mk("P", AppKind::Program),
        mk("NVIDIA App", AppKind::Program),
        mk("Steam", AppKind::Program),
        mk("Steam Deck Tools", AppKind::Program),
    ];
    let (_, a) = run(d.path(), apps);
    let o = |n: &str| a.owners.iter().find(|o| o.name == n).unwrap();
    assert!(eligible(o("G")) && eligible(o("P")) && eligible(o("Steam Deck Tools")));
    assert!(!eligible(o("NVIDIA App")) && !eligible(o("Steam")));
    let mut pf = o("P").clone();
    pf.key = "pf:p".into();
    assert!(!eligible(&pf));
    pf.key = "pub:p".into();
    assert!(!eligible(&pf));
}

#[test]
fn diskgod_not_eligible() {
    let d = tempfile::tempdir().unwrap();
    put(d.path(), r"Apps\disk-god\x.exe");
    let (_, a) = run(d.path(), vec![app("disk-god", AppKind::Program, "Windows 설치 목록", d.path().join(r"Apps\disk-god"))]);
    assert!(!eligible(a.owners.iter().find(|o| o.name == "disk-god").unwrap()));
}
