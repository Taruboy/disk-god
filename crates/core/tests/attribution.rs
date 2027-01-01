use disk_god_core::attribution::inventory::{AppKind, InstalledApp, Inventory};
use disk_god_core::attribution::*;
use disk_god_core::scan::*;
use std::fs;
use std::path::{Path, PathBuf};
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

fn run(root: &Path, apps: Vec<InstalledApp>) -> (Scan, Attribution) {
    let s = scan(root, &|_| {}).unwrap();
    let inv = Inventory { apps, warnings: vec![] };
    let a = attribute(&s, &inv, &Context::for_volume(root));
    (s, a)
}

fn app(name: &str, publisher: Option<&str>, kind: AppKind, source: &'static str, path: Option<PathBuf>) -> InstalledApp {
    InstalledApp {
        name: name.into(),
        publisher: publisher.map(Into::into),
        kind,
        source,
        install_path: path,
        last_played: None,
        steam_appid: None,
        playtime_min: None,
        uninstall: None,
        uninstall_key: None,
        version: None,
    }
}

fn alloc(s: &Scan, name: &str) -> u64 {
    s.nodes.iter().find(|n| &*n.name == name).unwrap_or_else(|| panic!("no node {name}")).allocated
}

fn owner<'a>(a: &'a Attribution, name: &str) -> &'a Owner {
    a.owners.iter().find(|o| o.name == name).unwrap_or_else(|| panic!("no owner {name}: {:?}", a.owners.iter().map(|o| &o.name).collect::<Vec<_>>()))
}

#[test]
fn install_dir_and_appdata_join_one_owner() {
    let d = vol();
    put(d.path(), r"Games\Foo\data.bin", 3000);
    put(d.path(), r"Users\u\AppData\Local\FooStudio\Foo\cache\c.bin", 1000);
    let foo = app("Foo", Some("FooStudio"), AppKind::Game, "Steam 설치 정보", Some(d.path().join(r"Games\Foo")));
    let (s, a) = run(d.path(), vec![foo]);
    let o = owner(&a, "Foo");
    assert_eq!(o.kind, OwnerKind::Game);
    assert_eq!(o.bytes, alloc(&s, "data.bin") + alloc(&s, "c.bin"));
    assert_eq!(o.locations.len(), 2);
    assert_eq!(o.removable, alloc(&s, "c.bin"));
    assert!(o.locations.iter().any(|l| l.in_install_dir));
    assert_eq!(o.evidence, "Steam 설치 정보");
    assert!(a.owners.iter().all(|o| o.kind != OwnerKind::Unlinked));
}

#[test]
fn nested_owner_bytes_not_double_counted() {
    let d = vol();
    put(d.path(), r"Users\u\Documents\proj\node_modules\x.js", 5000);
    put(d.path(), r"Users\u\Documents\a.txt", 2000);
    let (s, a) = run(d.path(), vec![]);
    let dev = a.owners.iter().find(|o| o.kind == OwnerKind::DevCache).unwrap();
    assert_eq!(dev.bytes, alloc(&s, "x.js"));
    assert_eq!(dev.removable, dev.bytes);
    assert_eq!(dev.name, "Node 패키지(node_modules)");
    let uf = a.owners.iter().find(|o| o.kind == OwnerKind::UserFiles).unwrap();
    assert_eq!(uf.bytes, alloc(&s, "a.txt"));
    assert_eq!(uf.name, "Documents");
}

#[test]
fn unlinked_appdata_is_reported() {
    let d = vol();
    put(d.path(), r"Users\u\AppData\Local\GhostApp\g.bin", 2000);
    let (s, a) = run(d.path(), vec![]);
    let o = owner(&a, r"AppData\Local\GhostApp");
    assert_eq!(o.kind, OwnerKind::Unlinked);
    assert_eq!(a.unlinked, alloc(&s, "g.bin"));
    assert_eq!(o.removable, 0);
    assert_eq!(o.evidence, "설치된 프로그램 목록·게임 런처와 연결되지 않음");
}

#[test]
fn stopword_names_do_not_match() {
    let d = vol();
    put(d.path(), r"Users\u\AppData\Local\Google\g.bin", 2000);
    let chrome = app("Chrome", Some("Google LLC"), AppKind::Program, "Windows 설치 목록", None);
    let (_, a) = run(d.path(), vec![chrome]);
    assert_eq!(owner(&a, r"AppData\Local\Google").kind, OwnerKind::Unlinked);
    assert!(a.owners.iter().all(|o| o.name != "Chrome"));
}

#[test]
fn removable_and_user_data_split() {
    let d = vol();
    put(d.path(), r"Games\Bar\Logs\a.bin", 4000);
    put(d.path(), r"Games\Bar\Saved\b.bin", 8000);
    put(d.path(), r"Games\Bar\main.pak", 20000);
    let bar = app("Bar", None, AppKind::Game, "Steam 설치 정보", Some(d.path().join(r"Games\Bar")));
    let (s, a) = run(d.path(), vec![bar]);
    let o = owner(&a, "Bar");
    assert_eq!(o.removable, alloc(&s, "a.bin"));
    assert_eq!(o.user_data, alloc(&s, "b.bin"));
    assert_eq!(o.bytes, alloc(&s, "a.bin") + alloc(&s, "b.bin") + alloc(&s, "main.pak"));
    assert_eq!(o.locations[0].removable_reasons, vec![("로그", alloc(&s, "a.bin"))]);
}

#[test]
fn unclassified_is_remainder() {
    let d = vol();
    put(d.path(), r"Misc\m.bin", 5000);
    put(d.path(), r"Users\u\Documents\a.txt", 2000);
    let (s, a) = run(d.path(), vec![]);
    assert_eq!(a.unclassified, alloc(&s, "m.bin"));
    let owned: u64 = a.owners.iter().map(|o| o.bytes).sum();
    assert_eq!(owned + a.unclassified, s.scanned_allocated());
}

#[test]
fn non_root_scan_attributes_without_panic() {
    let d = vol();
    put(d.path(), r"Users\u\Documents\sub\a.txt", 2000);
    let sub = d.path().join(r"Users\u\Documents\sub");
    let s = scan(&sub, &|_| {}).unwrap();
    let a = attribute(&s, &Inventory { apps: vec![], warnings: vec![] }, &Context::for_volume(d.path()));
    assert_eq!(a.unclassified, s.scanned_allocated());
}

#[test]
fn last_played_carried() {
    let d = vol();
    put(d.path(), r"Games\Foo\data.bin", 3000);
    let mut foo = app("Foo", None, AppKind::Game, "Steam 설치 정보", Some(d.path().join(r"Games\Foo")));
    foo.last_played = Some(SystemTime::UNIX_EPOCH);
    let (_, a) = run(d.path(), vec![foo]);
    assert_eq!(owner(&a, "Foo").last_played, Some(SystemTime::UNIX_EPOCH));
}

#[test]
fn owner_gets_app_source() {
    let d = vol();
    put(d.path(), r"Games\Foo\data.bin", 3000);
    let mut foo = app("Foo", None, AppKind::Game, "Steam 설치 정보", Some(d.path().join(r"Games\Foo")));
    foo.steam_appid = Some(7);
    foo.playtime_min = Some(60);
    let (_, a) = run(d.path(), vec![foo]);
    let o = owner(&a, "Foo");
    assert_eq!(o.app_source, Some("Steam 설치 정보"));
    assert_eq!(o.steam_appid, Some(7));
    assert_eq!(o.playtime_min, Some(60));
}

#[test]
fn install_path_beats_registry_duplicate() {
    let d = vol();
    put(d.path(), r"Games\Foo\data.bin", 3000);
    let p = d.path().join(r"Games\Foo");
    let reg = app("Steam App 1", None, AppKind::Program, "Windows 설치 목록", Some(p.clone()));
    let steam = app("Foo", None, AppKind::Game, "Steam 설치 정보", Some(p));
    let (_, a) = run(d.path(), vec![reg, steam]);
    let owners: Vec<_> = a.owners.iter().filter(|o| o.bytes > 0).collect();
    assert_eq!(owners.len(), 1);
    assert_eq!((owners[0].name.as_str(), owners[0].kind), ("Foo", OwnerKind::Game));
}

#[test]
fn program_files_unmatched_folder_is_program() {
    let d = vol();
    put(d.path(), r"Program Files\Mystery\m.dll", 3000);
    let (_, a) = run(d.path(), vec![]);
    let o = owner(&a, "Mystery");
    assert_eq!(o.kind, OwnerKind::Program);
    assert_eq!(o.evidence, "Program Files 아래 설치 폴더 (설치 목록과 연결 안 됨)");
}

#[test]
fn system_and_publisher_group() {
    let d = vol();
    put(d.path(), r"Windows\System32\k.dll", 3000);
    put(d.path(), r"Windows\WinSxS\w.dll", 4000);
    put(d.path(), r"ProgramData\Riot Games\Metadata\m.bin", 2000);
    put(d.path(), r"ProgramData\Riot Games\VALORANT\v.bin", 2000);
    let a1 = app("VALORANT", Some("Riot Games, Inc."), AppKind::Game, "Riot 설치 정보", None);
    let a2 = app("League of Legends", Some("Riot Games"), AppKind::Game, "Riot 설치 정보", None);
    let (s, a) = run(d.path(), vec![a1, a2]);
    assert_eq!(owner(&a, "Windows").bytes, alloc(&s, "k.dll"));
    assert_eq!(owner(&a, "구성 요소 저장소").bytes, alloc(&s, "w.dll"));
    assert_eq!(owner(&a, "Riot Games 공용 데이터").bytes, alloc(&s, "m.bin"));
    assert_eq!(owner(&a, "VALORANT").bytes, alloc(&s, "v.bin"));
    assert!(a.owners.windows(2).all(|w| (w[0].kind as u8, std::cmp::Reverse(w[0].bytes)) <= (w[1].kind as u8, std::cmp::Reverse(w[1].bytes))));
    assert!(a.owners.iter().enumerate().all(|(i, o)| o.id as usize == i));
}

#[test]
fn forced_publisher_subproduct_is_user_data() {
    let d = vol();
    put(d.path(), r"Users\u\Saved Games\Pub Studio\Game1\Logs\x.log", 3000);
    let a1 = app("Game1", Some("Pub Studio"), AppKind::Game, "Steam 설치 정보", None);
    let a2 = app("Game2", Some("Pub Studio"), AppKind::Game, "Steam 설치 정보", None);
    let (_, a) = run(d.path(), vec![a1, a2]);
    let o = owner(&a, "Game1");
    assert_eq!((o.removable, o.user_data), (0, o.bytes));
}

#[test]
fn unlinked_reports_dispositions() {
    let d = vol();
    put(d.path(), r"Users\u\AppData\Local\GhostApp\Cache\a", 3000);
    put(d.path(), r"Users\u\AppData\Local\GhostApp\Config\b", 3000);
    let (s, a) = run(d.path(), vec![]);
    let o = owner(&a, r"AppData\Local\GhostApp");
    assert_eq!(o.locations[0].removable_reasons, vec![("캐시", alloc(&s, "a"))]);
    assert_eq!(o.user_data, alloc(&s, "b"));
}

#[test]
fn dev_cache_name_skipped_inside_install_dir() {
    let d = vol();
    put(d.path(), r"Games\App\resources\app.asar.unpacked\node_modules\x", 3000);
    let p = app("App", None, AppKind::Program, "Windows 설치 목록", Some(d.path().join(r"Games\App")));
    let (s, a) = run(d.path(), vec![p]);
    assert!(a.owners.iter().all(|o| o.kind != OwnerKind::DevCache));
    let o = owner(&a, "App");
    assert_eq!(o.bytes, alloc(&s, "x"));
    assert_eq!(o.removable, 0);
}

#[test]
fn profile_dot_dir_is_unlinked() {
    let d = vol();
    put(d.path(), r"Users\u\.ghost\x", 3000);
    let (s, a) = run(d.path(), vec![]);
    assert_eq!(owner(&a, ".ghost").kind, OwnerKind::Unlinked);
    assert_eq!(a.unlinked, alloc(&s, "x"));
}

#[test]
fn registry_duplicate_of_launcher_name_dropped() {
    let d = vol();
    put(d.path(), r"Users\u\AppData\Local\Foo Game\x", 3000);
    let l = app("Foo Game", None, AppKind::Game, "Steam 설치 정보", None);
    let r = app("Foo  Game", None, AppKind::Program, "Windows 설치 목록", None);
    let (_, a) = run(d.path(), vec![r, l]);
    assert_eq!(owner(&a, "Foo Game").kind, OwnerKind::Game);
}

const PYC: &str = "Python 바이트코드 캐시";

#[test]
fn dev_caches_group_by_git_root() {
    let d = vol();
    put(d.path(), r"repo\.git\HEAD", 10);
    put(d.path(), r"repo\a\__pycache__\x.pyc", 3000);
    put(d.path(), r"repo\b\__pycache__\y.pyc", 3000);
    let (_, a) = run(d.path(), vec![]);
    let devs: Vec<_> = a.owners.iter().filter(|o| o.kind == OwnerKind::DevCache).collect();
    assert_eq!(devs.len(), 1);
    assert_eq!(devs[0].name, format!("repo ({PYC})"));
    assert_eq!(devs[0].locations.len(), 2);
}

#[test]
fn dev_cache_without_project_is_tool_only() {
    let d = vol();
    put(d.path(), r"loose\__pycache__\x.pyc", 3000);
    let (_, a) = run(d.path(), vec![]);
    assert_eq!(owner(&a, PYC).kind, OwnerKind::DevCache);
}

#[test]
fn dev_cache_uses_marker_file_project() {
    let d = vol();
    put(d.path(), r"proj\Cargo.toml", 10);
    put(d.path(), r"proj\target\x", 3000);
    let (_, a) = run(d.path(), vec![]);
    assert_eq!(owner(&a, "proj (Rust 빌드 캐시)").kind, OwnerKind::DevCache);
}

#[test]
fn known_dev_cache_under_profile_dot_dir_wins() {
    let d = vol();
    put(d.path(), r"Users\u\.cargo\registry\x", 3000);
    let (_, a) = run(d.path(), vec![]);
    assert_eq!(owner(&a, "Cargo 레지스트리 캐시").kind, OwnerKind::DevCache);
}

#[test]
fn virtual_disk_joins_folder_owner() {
    let d = vol();
    put(d.path(), r"Users\u\AppData\Local\Claude-Data\vm\rootfs.VHDX", 3000);
    put(d.path(), r"Users\u\AppData\Local\Claude-Data\x.bin", 1000);
    let (s, a) = run(d.path(), vec![]);
    let o = owner(&a, r"AppData\Local\Claude-Data");
    assert_eq!(o.bytes, alloc(&s, "rootfs.VHDX") + alloc(&s, "x.bin"));
    assert_eq!(o.locations[0].virtual_disk, alloc(&s, "rootfs.VHDX"));
    assert_eq!(o.removable, 0);
    assert!(a.owners.iter().all(|o| o.kind != OwnerKind::DevCache));
}

#[test]
fn virtual_disk_in_temp_is_not_removable() {
    let d = vol();
    put(d.path(), r"Users\u\AppData\Local\Temp\d.vhd", 3000);
    put(d.path(), r"Users\u\AppData\Local\Temp\t", 1000);
    let (s, a) = run(d.path(), vec![]);
    let l = &owner(&a, r"AppData\Local\Temp").locations[0];
    assert_eq!(l.virtual_disk, alloc(&s, "d.vhd"));
    assert_eq!(l.removable, alloc(&s, "t"));
    assert_eq!(l.removable_reasons, vec![("캐시", alloc(&s, "t"))]);
}

#[test]
fn app_name_version_suffix_does_not_block_match() {
    let d = vol();
    put(d.path(), r"Users\u\AppData\Roaming\Notion\x", 3000);
    let n = app("Notion 4.1.0", None, AppKind::Program, "Windows 설치 목록", None);
    let (_, a) = run(d.path(), vec![n]);
    let o = owner(&a, "Notion 4.1.0");
    assert_eq!(o.kind, OwnerKind::Program);
    assert_eq!(o.evidence, "폴더 이름 일치: 'Notion'");
}

#[test]
fn dev_cache_names_ignored_in_appdata_and_dot_dirs() {
    let d = vol();
    put(d.path(), r"Users\u\.vscode\extensions\x\node_modules\a.js", 3000);
    put(d.path(), r"Users\u\AppData\Roaming\npm\node_modules\b.js", 3000);
    put(d.path(), r"Users\u\AppData\Local\npm-cache\c", 3000);
    let (s, a) = run(d.path(), vec![]);
    let devs: Vec<_> = a.owners.iter().filter(|o| o.kind == OwnerKind::DevCache).collect();
    assert_eq!(devs.len(), 1, "{:?}", devs.iter().map(|o| &o.name).collect::<Vec<_>>());
    assert_eq!((devs[0].name.as_str(), devs[0].bytes), ("npm 캐시", alloc(&s, "c")));
    assert_eq!(owner(&a, ".vscode").kind, OwnerKind::Unlinked);
    assert_eq!(owner(&a, r"AppData\Roaming\npm").bytes, alloc(&s, "b.js"));
}

#[test]
fn install_path_on_windows_folder_is_ignored() {
    let d = vol();
    put(d.path(), r"Windows\System32\k.dll", 3000);
    put(d.path(), r"Users\u\Documents\a.txt", 2000);
    let bad = app("Driver Pack", None, AppKind::Program, "Windows 설치 목록", Some(d.path().join(r"Windows\System32")));
    let users = app("Shell Thing", None, AppKind::Program, "Windows 설치 목록", Some(d.path().join("Users")));
    let (s, a) = run(d.path(), vec![bad, users]);
    assert_eq!(owner(&a, "Windows").bytes, alloc(&s, "k.dll"));
    assert_eq!(owner(&a, "Documents").bytes, alloc(&s, "a.txt"));
    assert!(a.owners.iter().all(|o| o.name != "Driver Pack" && o.name != "Shell Thing"));
}

#[test]
fn local_programs_folder_is_program_install() {
    let d = vol();
    put(d.path(), r"Users\u\AppData\Local\Programs\Mystery\m.exe", 3000);
    put(d.path(), r"Users\u\AppData\Local\Programs\Notion\n.exe", 3000);
    let n = app("Notion", None, AppKind::Program, "Windows 설치 목록", None);
    let (_, a) = run(d.path(), vec![n]);
    let m = owner(&a, "Mystery");
    assert_eq!(m.kind, OwnerKind::Program);
    assert_eq!(m.evidence, r"사용자별 프로그램 폴더 (AppData\Local\Programs)");
    assert!(m.locations[0].in_install_dir);
    assert!(owner(&a, "Notion").locations[0].in_install_dir);
    assert!(a.owners.iter().all(|o| o.kind != OwnerKind::Unlinked));
}

#[test]
fn shared_name_flag_on_stopword_unlinked() {
    let d = vol();
    put(d.path(), r"Users\u\AppData\Local\Microsoft\x", 3000);
    put(d.path(), r"Users\u\AppData\Local\GhostApp\y", 3000);
    let (_, a) = run(d.path(), vec![]);
    assert!(owner(&a, r"AppData\Local\Microsoft").shared_name);
    assert!(!owner(&a, r"AppData\Local\GhostApp").shared_name);
}

#[test]
fn publisher_subproduct_in_program_files_keeps_install_flag() {
    let d = vol();
    put(d.path(), r"Program Files\Pub Studio\Tool1\t.exe", 3000);
    let a1 = app("Tool1", Some("Pub Studio"), AppKind::Program, "Windows 설치 목록", None);
    let a2 = app("Tool2", Some("Pub Studio"), AppKind::Program, "Windows 설치 목록", None);
    let (_, a) = run(d.path(), vec![a1, a2]);
    let o = owner(&a, "Tool1");
    assert!(o.locations[0].in_install_dir);
    assert_eq!(o.evidence, "폴더 이름 일치: 'Tool1'");
}

#[test]
fn child_of_unmatched_appdata_folder_matches_app() {
    let d = vol();
    put(d.path(), r"Users\u\AppData\LocalLow\Indie Studio\Cool Game\save.dat", 3000);
    put(d.path(), r"Users\u\AppData\LocalLow\Indie Studio\other.bin", 2000);
    let g = app("Cool Game", None, AppKind::Game, "Steam 설치 정보", None);
    let (s, a) = run(d.path(), vec![g]);
    let o = owner(&a, "Cool Game");
    assert_eq!((o.kind, o.bytes), (OwnerKind::Game, alloc(&s, "save.dat")));
    assert_eq!(owner(&a, r"AppData\LocalLow\Indie Studio").bytes, alloc(&s, "other.bin"));
}

#[test]
fn owner_root_name_sets_disposition() {
    let d = vol();
    put(d.path(), r"Users\u\AppData\Local\Temp\t", 3000);
    put(d.path(), r"Users\u\AppData\Local\CrashDumps\c", 3000);
    let (s, a) = run(d.path(), vec![]);
    assert_eq!(owner(&a, r"AppData\Local\Temp").locations[0].removable_reasons, vec![("캐시", alloc(&s, "t"))]);
    assert_eq!(owner(&a, r"AppData\Local\CrashDumps").locations[0].removable_reasons, vec![("크래시 덤프", alloc(&s, "c"))]);
}

#[test]
fn marker_file_makes_dev_cache_anywhere() {
    let d = vol();
    put(d.path(), r"Users\u\.cargo-targets\disk-god\.rustc_info.json", 10);
    put(d.path(), r"Users\u\.cargo-targets\disk-god\release\x.exe", 5000);
    put(d.path(), r"Users\u\AppData\Local\uv\cache\CACHEDIR.TAG", 10);
    put(d.path(), r"Users\u\AppData\Local\uv\cache\w.whl", 3000);
    let (s, a) = run(d.path(), vec![]);
    let r = owner(&a, r".cargo-targets\disk-god (Rust 빌드 캐시)");
    assert_eq!(r.kind, OwnerKind::DevCache);
    assert_eq!(r.bytes, alloc(&s, ".rustc_info.json") + alloc(&s, "x.exe"));
    assert_eq!(r.removable, r.bytes);
    assert_eq!(owner(&a, r"uv\cache (캐시 폴더)").kind, OwnerKind::DevCache);
}

#[test]
fn name_rule_wins_over_marker() {
    let d = vol();
    put(d.path(), r"Users\u\Documents\p\Cargo.toml", 10);
    put(d.path(), r"Users\u\Documents\p\target\CACHEDIR.TAG", 10);
    let (_, a) = run(d.path(), vec![]);
    assert!(a.owners.iter().any(|o| o.name == "p (Rust 빌드 캐시)"));
    assert!(a.owners.iter().all(|o| !o.name.contains("캐시 폴더")));
}

#[test]
fn known_path_wins_over_marker() {
    let d = vol();
    put(d.path(), r"Users\u\.cargo\registry\CACHEDIR.TAG", 10);
    let (_, a) = run(d.path(), vec![]);
    assert_eq!(owner(&a, "Cargo 레지스트리 캐시").kind, OwnerKind::DevCache);
}

#[test]
fn marker_in_install_root_stays_with_app() {
    let d = vol();
    put(d.path(), r"Games\Bar\CACHEDIR.TAG", 10);
    put(d.path(), r"Games\Bar\b.bin", 3000);
    let bar = app("Bar", None, AppKind::Game, "Steam 설치 정보", Some(d.path().join(r"Games\Bar")));
    let (s, a) = run(d.path(), vec![bar]);
    assert_eq!(owner(&a, "Bar").bytes, alloc(&s, "CACHEDIR.TAG") + alloc(&s, "b.bin"));
    assert!(a.owners.iter().all(|o| o.kind != OwnerKind::DevCache));
}

#[test]
fn marker_inside_install_dir_stays_with_app() {
    let d = vol();
    put(d.path(), r"Games\Foo\shaders\CACHEDIR.TAG", 10);
    put(d.path(), r"Games\Foo\shaders\s.bin", 3000);
    let foo = app("Foo", None, AppKind::Game, "Steam 설치 정보", Some(d.path().join(r"Games\Foo")));
    let (s, a) = run(d.path(), vec![foo]);
    assert_eq!(owner(&a, "Foo").bytes, alloc(&s, "CACHEDIR.TAG") + alloc(&s, "s.bin"));
    assert!(a.owners.iter().all(|o| o.kind != OwnerKind::DevCache));
}

#[test]
fn app_key_survives_inventory_order() {
    let d = vol();
    put(d.path(), r"Games\Foo\a.bin", 1000);
    put(d.path(), r"Games\Bar\b.bin", 1000);
    let mk = |n: &str, p: &str| app(n, None, AppKind::Game, "Steam 설치 정보", Some(d.path().join(p)));
    let (_, a1) = run(d.path(), vec![mk("Foo 1.2.3", r"Games\Foo"), mk("Bar", r"Games\Bar")]);
    let (_, a2) = run(d.path(), vec![mk("Bar", r"Games\Bar"), mk("Foo 1.2.3", r"Games\Foo")]);
    for n in ["Foo 1.2.3", "Bar"] {
        assert_eq!(owner(&a1, n).key, owner(&a2, n).key);
    }
    assert_eq!(owner(&a1, "Foo 1.2.3").key, "app:Steam 설치 정보:foo");
}

#[test]
fn dev_project_set_only_for_project_caches() {
    let d = vol();
    put(d.path(), r"Users\u\Documents\p\Cargo.toml", 10);
    put(d.path(), r"Users\u\Documents\p\target\x", 3000);
    put(d.path(), r".cargo-targets\d\.rustc_info.json", 3000);
    put(d.path(), r"Users\u\AppData\Local\npm-cache\c", 3000);
    let (s, a) = run(d.path(), vec![]);
    let p = owner(&a, "p (Rust 빌드 캐시)");
    let pn = s.nodes.iter().position(|n| &*n.name == "p").unwrap() as NodeId;
    assert_eq!(p.dev_project, Some(pn));
    assert_eq!(p.dev_tool, Some("Rust 빌드 캐시"));
    let marker = a.owners.iter().find(|o| o.kind == OwnerKind::DevCache && o.name.contains(".cargo-targets")).unwrap();
    assert_eq!(marker.dev_project, None);
    assert!(marker.dev_tool.is_some());
    let npm = owner(&a, "npm 캐시");
    assert_eq!((npm.dev_project, npm.key.as_str()), (None, "dev:|npm 캐시"));
}

fn id(s: &Scan, name: &str) -> NodeId {
    s.nodes.iter().position(|n| &*n.name == name).unwrap_or_else(|| panic!("no node {name}")) as NodeId
}

fn roots(o: &Owner) -> std::collections::HashSet<NodeId> {
    o.locations.iter().flat_map(|l| l.removable_roots.iter().copied()).collect()
}

#[test]
fn removable_roots_are_topmost() {
    let d = vol();
    put(d.path(), r"Games\Foo\Logs\a.log", 1000);
    put(d.path(), r"Games\Foo\Logs\old\b.log", 1000);
    put(d.path(), r"Games\Foo\x.dmp", 1000);
    put(d.path(), r"Games\Foo\Saved\c.log", 1000);
    let foo = app("Foo", None, AppKind::Game, "Steam 설치 정보", Some(d.path().join(r"Games\Foo")));
    let (s, a) = run(d.path(), vec![foo]);
    assert_eq!(roots(owner(&a, "Foo")), [id(&s, "Logs"), id(&s, "x.dmp")].into());
}

#[test]
fn vhdx_in_cache_not_a_root() {
    let d = vol();
    put(d.path(), r"Games\Foo\Cache\d.vhdx", 1000);
    put(d.path(), r"Games\Foo\Cache\e", 1000);
    let foo = app("Foo", None, AppKind::Game, "Steam 설치 정보", Some(d.path().join(r"Games\Foo")));
    let (s, a) = run(d.path(), vec![foo]);
    assert_eq!(roots(owner(&a, "Foo")), [id(&s, "Cache")].into());
}

#[test]
fn database_logs_not_removable() {
    let d = vol();
    put(d.path(), r"Games\Foo\Local Storage\leveldb\000003.log", 1000);
    put(d.path(), r"Games\Foo\Local Storage\leveldb\MANIFEST-000001", 100);
    put(d.path(), r"Games\Foo\Local Storage\leveldb\CURRENT", 16);
    put(d.path(), r"Games\Foo\esedb\edb00001.log", 1000);
    put(d.path(), r"Games\Foo\esedb\edb.chk", 100);
    put(d.path(), r"Games\Foo\debug.log", 1000);
    let foo = app("Foo", None, AppKind::Game, "Steam 설치 정보", Some(d.path().join(r"Games\Foo")));
    let (s, a) = run(d.path(), vec![foo]);
    let o = owner(&a, "Foo");
    assert_eq!(roots(o), [id(&s, "debug.log")].into());
    assert_eq!(o.removable, alloc(&s, "debug.log"));
}

#[test]
fn cache_folder_holding_database_not_a_root() {
    let d = vol();
    for f in ["CURRENT", "MANIFEST-000001", "000003.log", "Cookies"] {
        put(d.path(), &format!(r"Games\Foo\Cache\{f}"), 1000);
    }
    put(d.path(), r"Games\Foo\Cache\GPUCache\data_1", 3000);
    let foo = app("Foo", None, AppKind::Game, "Steam 설치 정보", Some(d.path().join(r"Games\Foo")));
    let (s, a) = run(d.path(), vec![foo]);
    let o = owner(&a, "Foo");
    assert_eq!(roots(o), [id(&s, "GPUCache")].into());
    assert_eq!(o.removable, alloc(&s, "data_1"));
}

#[test]
fn user_data_roots_topmost() {
    let d = vol();
    put(d.path(), r"Games\Foo\Saved\Config\a.ini", 1000);
    put(d.path(), r"Games\Foo\Saved\Logs\l.log", 1000);
    put(d.path(), r"Games\Foo\main.pak", 1000);
    let foo = app("Foo", None, AppKind::Game, "Steam 설치 정보", Some(d.path().join(r"Games\Foo")));
    let (s, a) = run(d.path(), vec![foo]);
    let ud: std::collections::HashSet<NodeId> =
        owner(&a, "Foo").locations.iter().flat_map(|l| l.user_data_roots.iter().copied()).collect();
    assert_eq!(ud, [id(&s, "Saved")].into());
}

#[test]
fn uninstall_string_carried_to_owner() {
    let d = vol();
    put(d.path(), r"Games\Foo\main.pak", 1000);
    let mut foo = app("Foo", None, AppKind::Game, "Windows 설치 목록", Some(d.path().join(r"Games\Foo")));
    foo.uninstall = Some(r#""C:\x\unins000.exe" /SILENT"#.into());
    foo.uninstall_key = Some(r"HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall\{id}".into());
    let (_, a) = run(d.path(), vec![foo]);
    let o = owner(&a, "Foo");
    assert_eq!(o.uninstall.as_deref(), Some(r#""C:\x\unins000.exe" /SILENT"#));
    assert_eq!(o.uninstall_key.as_deref(), Some(r"HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall\{id}"));
}

// ---- v0.5.2: LocalLow games and vendor product folders ----

#[test]
fn locallow_unity_game_linked() {
    for publisher in [None, Some("Team Cherry")] {
        let d = vol();
        put(d.path(), r"Users\u\AppData\LocalLow\Team Cherry\Hollow Knight\user1.dat", 3000);
        let hk = app("Hollow Knight", publisher, AppKind::Game, "Steam 설치 정보", None);
        let (s, a) = run(d.path(), vec![hk]);
        let o = owner(&a, "Hollow Knight");
        assert_eq!(o.bytes, alloc(&s, "user1.dat"));
        assert!(o.locations.iter().all(|l| l.backup_whole));
        assert!(a.owners.iter().all(|o| o.kind != OwnerKind::Unlinked));
    }
}

#[test]
fn locallow_version_suffix_ignored() {
    let d = vol();
    put(d.path(), r"Users\u\AppData\LocalLow\Studio\Foo Game 2024\s.dat", 3000);
    let foo = app("Foo Game", None, AppKind::Game, "Steam 설치 정보", None);
    let (_, a) = run(d.path(), vec![foo]);
    assert!(owner(&a, "Foo Game").locations[0].backup_whole);
}

#[test]
fn locallow_company_level_not_linked() {
    let d = vol();
    put(d.path(), r"Users\u\AppData\LocalLow\Team Cherry\Other Thing\x.dat", 3000);
    let hk = app("Hollow Knight", Some("Team Cherry"), AppKind::Game, "Steam 설치 정보", None);
    let (_, a) = run(d.path(), vec![hk]);
    assert!(a.owners.iter().all(|o| o.name != "Hollow Knight"));
    assert!(a.owners.iter().any(|o| o.name == "Team Cherry 공용 데이터"));
    let d = vol();
    put(d.path(), r"Users\u\AppData\LocalLow\Hollow\y.dat", 3000);
    let hk = app("Hollow Knight", None, AppKind::Game, "Steam 설치 정보", None);
    let (_, a) = run(d.path(), vec![hk]);
    assert!(a.owners.iter().all(|o| o.name != "Hollow Knight"));
}

fn jb(name: &str) -> InstalledApp {
    app(name, Some("JetBrains s.r.o."), AppKind::Program, "Windows 설치 목록", None)
}

fn jb_vol(folders: &[&str]) -> tempfile::TempDir {
    let d = vol();
    for f in folders {
        put(d.path(), &format!(r"Users\u\AppData\Roaming\JetBrains\{f}\options\a.xml"), 1000);
    }
    d
}

fn has_loc(a: &Attribution, owner_name: &str) -> bool {
    a.owners.iter().find(|o| o.name == owner_name).is_some_and(|o| !o.locations.is_empty())
}

#[test]
fn jetbrains_alias_links_intellij() {
    let d = jb_vol(&["IdeaIC2025.2"]);
    let (s, a) = run(d.path(), vec![jb("IntelliJ IDEA Community Edition 2025.2")]);
    let o = owner(&a, "IntelliJ IDEA Community Edition 2025.2");
    assert_eq!(o.bytes, alloc(&s, "a.xml"));
    assert!(o.locations.iter().all(|l| l.backup_whole));
}

#[test]
fn old_version_folder_not_linked() {
    let d = jb_vol(&["IdeaIC2025.2", "IdeaIC2024.3"]);
    let (_, a) = run(d.path(), vec![jb("IntelliJ IDEA Community Edition 2025.2")]);
    assert_eq!(owner(&a, "IntelliJ IDEA Community Edition 2025.2").locations.len(), 1);
    assert!(has_loc(&a, "JetBrains 공용 데이터"));
}

#[test]
fn version_from_registry_display_version() {
    let d = jb_vol(&["IdeaIC2025.2", "IdeaIC2024.3"]);
    let mut i = jb("IntelliJ IDEA Community Edition");
    i.version = Some("252.23892.409".into()); // not a year: 252.23 never equals 2025.2, so nothing links
    let (_, a) = run(d.path(), vec![i]);
    assert!(a.owners.iter().all(|o| o.name != "IntelliJ IDEA Community Edition"));
    let mut i = jb("IntelliJ IDEA Community Edition");
    i.version = Some("2025.2.1".into());
    let (_, a) = run(d.path(), vec![i]);
    assert_eq!(owner(&a, "IntelliJ IDEA Community Edition").locations.len(), 1);
}

#[test]
fn two_versions_each_own_folder() {
    let d = jb_vol(&["IdeaIC2025.2", "IdeaIC2024.3"]);
    let (s, a) = run(d.path(), vec![jb("IntelliJ IDEA Community Edition 2025.2"), jb("IntelliJ IDEA Community Edition 2024.3")]);
    for n in ["IntelliJ IDEA Community Edition 2025.2", "IntelliJ IDEA Community Edition 2024.3"] {
        let o = owner(&a, n);
        assert_eq!((o.locations.len(), o.bytes), (1, alloc(&s, "a.xml")));
    }
    assert!(!has_loc(&a, "JetBrains 공용 데이터"));
}

#[test]
fn other_vendor_product_not_linked() {
    let d = jb_vol(&["PyCharm2025.2"]);
    let (_, a) = run(d.path(), vec![jb("IntelliJ IDEA Community Edition 2025.2")]);
    assert!(a.owners.iter().all(|o| o.name != "IntelliJ IDEA Community Edition 2025.2"));
    assert!(has_loc(&a, "JetBrains 공용 데이터"));
}

#[test]
fn ambiguous_prefix_not_linked() {
    let d = vol();
    put(d.path(), r"Users\u\AppData\Roaming\Acme\FooTool\a.cfg", 1000);
    let apps = vec![
        app("FooTool Pro", Some("Acme Inc."), AppKind::Program, "Windows 설치 목록", None),
        app("FooTool Lite", Some("Acme Inc."), AppKind::Program, "Windows 설치 목록", None),
    ];
    let (_, a) = run(d.path(), apps);
    assert!(a.owners.iter().all(|o| o.name != "FooTool Pro" && o.name != "FooTool Lite"));
    // a single owner does link by prefix, and Local\ links are not whole-folder backups
    let d = vol();
    put(d.path(), r"Users\u\AppData\Roaming\Acme\FooTool\a.cfg", 1000);
    put(d.path(), r"Users\u\AppData\Local\Acme\FooTool\b.cfg", 1000);
    let two = vec![
        app("FooTool Pro", Some("Acme Inc."), AppKind::Program, "Windows 설치 목록", None),
        app("Other Thing", Some("Acme Inc."), AppKind::Program, "Windows 설치 목록", None),
    ];
    let (_, a) = run(d.path(), two);
    let o = owner(&a, "FooTool Pro");
    assert_eq!(o.locations.len(), 2);
    assert_eq!(o.locations.iter().filter(|l| l.backup_whole).count(), 1);
}

#[test]
fn pycharmce_folder_not_linked_to_pro() {
    let d = jb_vol(&["PyCharmCE2025.2", "PyCharm2025.2"]);
    let ce = jb("PyCharm Community Edition 2025.2");
    let pro = jb("PyCharm 2025.2");
    let (_, a) = run(d.path(), vec![ce, pro]);
    for n in ["PyCharm Community Edition 2025.2", "PyCharm 2025.2"] {
        assert_eq!(owner(&a, n).locations.len(), 1, "{n}");
    }
    assert!(!has_loc(&a, "JetBrains 공용 데이터"));
    // only Pro installed: the CE folder is not Pro's
    let (_, a) = run(d.path(), vec![jb("PyCharm 2025.2")]);
    assert_eq!(owner(&a, "PyCharm 2025.2").locations.len(), 1);
    assert!(has_loc(&a, "JetBrains 공용 데이터"));
}

#[test]
fn ultimate_folder_not_linked_to_community() {
    let d = jb_vol(&["IntelliJIdea2025.2"]);
    let (_, a) = run(d.path(), vec![jb("IntelliJ IDEA Community Edition 2025.2")]);
    assert!(a.owners.iter().all(|o| o.name != "IntelliJ IDEA Community Edition 2025.2"));
    assert!(has_loc(&a, "JetBrains 공용 데이터"));
}

#[test]
fn program_files_prefix_sibling_not_linked() {
    let d = vol();
    fs::create_dir_all(d.path().join("Program Files")).unwrap();
    put(d.path(), r"Program Files\Acme\FooTool\x.bin", 1000);
    let foo = app("FooTool Pro", Some("Acme Inc."), AppKind::Program, "Windows 설치 목록", None);
    let other = app("Other Thing", Some("Acme Inc."), AppKind::Program, "Windows 설치 목록", None);
    let (_, a) = run(d.path(), vec![foo, other]);
    assert!(a.owners.iter().all(|o| o.name != "FooTool Pro"));
}

#[test]
fn locallow_short_number_is_part_of_name() {
    let d = vol();
    put(d.path(), r"Users\u\AppData\LocalLow\Studio\Foo Game 2\s.dat", 3000);
    let foo = app("Foo Game", None, AppKind::Game, "Steam 설치 정보", None);
    let (_, a) = run(d.path(), vec![foo]);
    assert!(a.owners.iter().all(|o| o.name != "Foo Game"));
}

#[test]
fn dev_cache_removable_excludes_virtual_disk() {
    let d = vol();
    put(d.path(), r"Users\u\AppData\Local\npm-cache\d.vhdx", 100);
    put(d.path(), r"Users\u\AppData\Local\npm-cache\f", 50);
    let (s, a) = run(d.path(), vec![]);
    let o = a.owners.iter().find(|o| o.kind == OwnerKind::DevCache).unwrap();
    let al = |n: &str| s.nodes.iter().find(|x| &*x.name == n).unwrap().allocated;
    let l = &o.locations[0];
    assert_eq!(l.virtual_disk, al("d.vhdx"));
    assert_eq!(l.removable, al("f"));
    assert_eq!(o.removable, al("f"));
    assert_eq!(l.removable_reasons.iter().map(|r| r.1).sum::<u64>(), al("f"));
    assert_eq!(l.bytes, al("d.vhdx") + al("f"));
}

fn loc_paths(s: &Scan, o: &Owner) -> Vec<PathBuf> {
    o.locations.iter().map(|l| s.path_of(l.node)).collect()
}

/// A5: the real Documents folder inside OneDrive is carved out of the OneDrive location and gets the Documents rules.
#[test]
fn onedrive_documents_get_documents_rules() {
    let d = vol();
    let r = d.path();
    put(r, r"Users\u\OneDrive\문서\My Games\FooQuest\save.dat", 3000);
    put(r, r"Users\u\OneDrive\문서\SomeApp\config.json", 2000);
    put(r, r"Users\u\OneDrive\문서\note.txt", 500);
    put(r, r"Users\u\OneDrive\photo.jpg", 1000);
    let docs = r.join(r"Users\u\OneDrive\문서");
    let s = scan(r, &|_| {}).unwrap();
    let apps = vec![
        app("FooQuest", None, AppKind::Game, "Steam 설치 정보", None),
        app("SomeApp", None, AppKind::Program, "Steam 설치 정보", None),
    ];
    let ctx = Context { documents: Some(docs.clone()), saved_games: None, ..Context::for_volume(r) };
    let a = attribute(&s, &Inventory { apps, warnings: vec![] }, &ctx);
    let foo = owner(&a, "FooQuest");
    assert_eq!((foo.bytes, foo.user_data, foo.removable), (alloc(&s, "save.dat"), alloc(&s, "save.dat"), 0), "My Games is forced user data");
    let some = owner(&a, "SomeApp");
    assert_eq!(loc_paths(&s, some), [docs.join("SomeApp")]);
    assert_eq!(some.bytes, alloc(&s, "config.json"));
    let docs_o = owner(&a, "Documents");
    assert_eq!(docs_o.kind, OwnerKind::UserFiles);
    assert_eq!(loc_paths(&s, docs_o), std::slice::from_ref(&docs));
    assert_eq!(docs_o.bytes, alloc(&s, "note.txt"));
    assert_eq!(owner(&a, "OneDrive").bytes, alloc(&s, "photo.jpg"), "the OneDrive location excludes the 문서 subtree");
}

/// A5 / Review Focus 2: Documents redirected outside the profile (D:\Docs-like) still gets the Documents rules,
/// and nothing under the profile is carved.
#[test]
fn documents_outside_profile() {
    let d = vol();
    let r = d.path();
    put(r, r"Docs\My Games\FooQuest\save.dat", 3000);
    put(r, r"Docs\SomeApp\config.json", 2000);
    put(r, r"Docs\d.txt", 400);
    put(r, r"Users\u\OneDrive\문서\a.txt", 100);
    put(r, r"Users\u\OneDrive\문서\My Games\BarQuest\b.dat", 200);
    put(r, r"Users\u\Documents\x.txt", 300);
    let docs = r.join("Docs");
    let apps = || {
        vec![
            app("FooQuest", None, AppKind::Game, "Steam 설치 정보", None),
            app("BarQuest", None, AppKind::Game, "Steam 설치 정보", None),
            app("SomeApp", None, AppKind::Program, "Steam 설치 정보", None),
        ]
    };
    let ctx = || Context { documents: Some(docs.clone()), saved_games: None, ..Context::for_volume(r) };

    // same volume: the known folder is a plain folder on the scanned volume
    let s = scan(r, &|_| {}).unwrap();
    let a = attribute(&s, &Inventory { apps: apps(), warnings: vec![] }, &ctx());
    let foo = owner(&a, "FooQuest");
    assert_eq!((foo.user_data, foo.removable), (alloc(&s, "save.dat"), 0));
    assert_eq!(loc_paths(&s, owner(&a, "SomeApp")), [docs.join("SomeApp")]);
    let onedrive = owner(&a, "OneDrive");
    assert_eq!(loc_paths(&s, onedrive), [r.join(r"Users\u\OneDrive")]);
    assert_eq!(onedrive.bytes, alloc(&s, "a.txt") + alloc(&s, "b.dat"), r"OneDrive\문서 is not carved");
    assert!(!a.owners.iter().any(|o| o.name == "BarQuest"), "no Documents rules inside OneDrive when Documents is elsewhere");
    let docs_locs: Vec<PathBuf> = a.owners.iter().filter(|o| o.name == "Documents").flat_map(|o| loc_paths(&s, o)).collect();
    assert!(docs_locs.contains(&docs), "{docs_locs:?}");
    assert!(docs_locs.contains(&r.join(r"Users\u\Documents")), "the profile's own Documents keeps its name rules");

    // separate scan root: the known folder is the scan root itself
    let s2 = scan(&docs, &|_| {}).unwrap();
    let a2 = attribute(&s2, &Inventory { apps: apps(), warnings: vec![] }, &ctx());
    assert_eq!(owner(&a2, "FooQuest").user_data, alloc(&s2, "save.dat"));
    assert_eq!(loc_paths(&s2, owner(&a2, "SomeApp")), [docs.join("SomeApp")]);
}

/// A5: Documents moved to a drive root does not turn the whole drive into "Documents".
#[test]
fn documents_at_volume_root_is_not_whole_drive() {
    let d = vol();
    let r = d.path();
    put(r, r"Stuff\a.txt", 500);
    let ctx = Context { documents: Some(r.to_path_buf()), saved_games: None, ..Context::for_volume(r) };
    let s = scan(r, &|_| {}).unwrap();
    let a = attribute(&s, &Inventory { apps: vec![], warnings: vec![] }, &ctx);
    let docs_locs: Vec<PathBuf> = a.owners.iter().filter(|o| o.name == "Documents").flat_map(|o| loc_paths(&s, o)).collect();
    assert!(!docs_locs.contains(&r.to_path_buf()), "{docs_locs:?}");
}
