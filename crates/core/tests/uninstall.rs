use disk_god_core::attribution::{Owner, OwnerKind};
use disk_god_core::uninstall::*;
use std::fs;
use std::path::Path;
use std::sync::atomic::AtomicBool;

fn owner(kind: OwnerKind, key: &str, source: Option<&'static str>, appid: Option<u32>, unin: Option<&str>) -> Owner {
    Owner {
        id: 1,
        kind,
        name: "Test Game".into(),
        evidence: String::new(),
        bytes: 0,
        removable: 0,
        user_data: 0,
        last_played: None,
        app_source: source,
        steam_appid: appid,
        playtime_min: None,
        uninstall: unin.map(String::from),
        uninstall_key: None,
        locations: vec![],
        shared_name: false,
        key: key.into(),
        dev_project: None,
        dev_tool: None,
    }
}

fn touch(p: &Path) {
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    fs::write(p, b"x").unwrap();
}

#[test]
fn quoted_path_and_args() {
    let d = tempfile::tempdir().unwrap();
    let exe = d.path().join("u.exe");
    touch(&exe);
    let c = parse_command(&format!("\"{}\" /S --foo /silent", exe.display())).unwrap();
    assert_eq!(c.exe, exe);
    assert_eq!(c.args, "--foo");
    assert_eq!(c.stripped, vec!["/S", "/silent"]);
}

#[test]
fn unquoted_path_with_spaces() {
    let d = tempfile::tempdir().unwrap();
    let exe = d.path().join("Program Files").join("X").join("uninst.exe");
    touch(&exe);
    let c = parse_command(&format!("{} /S --foo", exe.display())).unwrap();
    assert_eq!(c.exe, exe);
    assert_eq!(c.args, "--foo");
    assert_eq!(c.stripped, vec!["/S"]);
}

#[test]
fn msi_i_becomes_x() {
    let c = parse_command("MsiExec.exe /I{12345678-1234-1234-1234-123456789ABC} /qn").unwrap();
    assert!(c.exe.is_absolute() && c.exe.is_file());
    assert_eq!(c.args, "/X{12345678-1234-1234-1234-123456789ABC}");
    assert_eq!(c.stripped, vec!["/qn"]);
    let c = parse_command("msiexec /i{AB}").unwrap();
    assert_eq!(c.args, "/X{AB}");
}

#[test]
fn missing_exe_rejected() {
    let d = tempfile::tempdir().unwrap();
    let r = parse_command(&format!("\"{}\" /S", d.path().join("nope.exe").display()));
    assert_eq!(r.unwrap_err(), "제거 프로그램 파일이 없습니다");
    assert_eq!(parse_command(&format!("{} /S", d.path().join("nope.exe").display())).unwrap_err(), "제거 프로그램 파일이 없습니다");
}

#[test]
fn all_silent_tokens_stripped() {
    let d = tempfile::tempdir().unwrap();
    let exe = d.path().join("u.exe");
    touch(&exe);
    let c = parse_command(&format!("\"{}\" /S /SILENT /VERYSILENT /quiet /qn /passive -silent --silent /s /Silent keep", exe.display())).unwrap();
    assert_eq!(c.args, "keep");
    assert_eq!(c.stripped.len(), 10);
    // not exact tokens: kept
    let c = parse_command(&format!("\"{}\" /Silentx /SP-", exe.display())).unwrap();
    assert_eq!(c.args, "/Silentx /SP-");
}

#[test]
fn steam_and_xbox_methods() {
    let o = owner(OwnerKind::Game, "g", Some("Steam 설치 정보"), Some(440), None);
    assert!(matches!(method_for(&o), Ok(UninstallMethod::SteamUri(440))));
    let o = owner(OwnerKind::Game, "g", Some("Xbox 게임 폴더"), None, None);
    assert!(matches!(method_for(&o), Ok(UninstallMethod::WindowsApps)));
    let o = owner(OwnerKind::Game, "g", Some("Windows 설치 목록"), None, None);
    assert_eq!(method_for(&o).unwrap_err(), "제거 방법을 찾지 못했습니다 · Windows 설정 > 앱에서 지워 주세요");
    let d = tempfile::tempdir().unwrap();
    let exe = d.path().join("u.exe");
    touch(&exe);
    let o = owner(OwnerKind::Program, "app:x", Some("Windows 설치 목록"), None, Some(&format!("\"{}\" /S", exe.display())));
    assert!(matches!(method_for(&o), Ok(UninstallMethod::Command(_))));
}

#[test]
fn ineligible_rejected() {
    let o = owner(OwnerKind::System, "s", None, None, Some("x"));
    assert_eq!(method_for(&o).unwrap_err(), "제거 대상이 아닙니다");
    let o = owner(OwnerKind::Program, "notapp", None, None, Some("x"));
    assert_eq!(method_for(&o).unwrap_err(), "제거 대상이 아닙니다");
}

fn fake(dir: &Path, body: &str) -> UninstallMethod {
    let bat = dir.join("fake-uninstall.bat");
    fs::write(&bat, format!("@echo off\r\n{body}\r\n")).unwrap();
    UninstallMethod::Command(UninstallCommand { exe: bat, args: String::new(), stripped: vec![] })
}

#[test]
fn run_waits_for_fake_uninstaller() {
    let d = tempfile::tempdir().unwrap();
    let mark = d.path().join("mark.txt");
    let m = fake(d.path(), &format!("echo done> \"{}\"\r\nexit /b 3", mark.display()));
    let out = run(&m, &AtomicBool::new(false)).unwrap();
    assert!(matches!(out, RunOutcome::Exited(3)), "{out:?}");
    assert!(mark.exists());
}

#[test]
fn stop_waiting_returns_launched() {
    let d = tempfile::tempdir().unwrap();
    let m = fake(d.path(), "ping -n 6 127.0.0.1 >nul");
    let out = run(&m, &AtomicBool::new(true)).unwrap();
    assert!(matches!(out, RunOutcome::Launched), "{out:?}");
}

#[test]
fn quick_exit_with_folder_left() {
    let d = tempfile::tempdir().unwrap();
    let install = d.path().join("game");
    fs::create_dir_all(&install).unwrap();
    let m = fake(d.path(), "exit /b 0");
    let out = run(&m, &AtomicBool::new(false)).unwrap();
    assert!(matches!(out, RunOutcome::Exited(0)));
    assert_eq!(is_gone(Some(&install), None), Gone::No);
    fs::remove_dir_all(&install).unwrap();
    assert_eq!(is_gone(Some(&install), None), Gone::Yes);
    assert_eq!(is_gone(None, None), Gone::Unknown);
}

#[test]
fn gone_by_registry_key() {
    use windows_sys::Win32::System::Registry::*;
    let sub = format!(r"Software\disk-god-test-{}", std::process::id());
    let w: Vec<u16> = sub.encode_utf16().chain(Some(0)).collect();
    let mut h: HKEY = std::ptr::null_mut();
    assert_eq!(unsafe { RegCreateKeyExW(HKEY_CURRENT_USER, w.as_ptr(), 0, std::ptr::null(), 0, KEY_ALL_ACCESS, std::ptr::null(), &mut h, std::ptr::null_mut()) }, 0);
    unsafe { RegCloseKey(h) };
    let full = format!(r"HKCU\{sub}");
    let before = is_gone(None, Some(&full));
    unsafe { RegDeleteKeyW(HKEY_CURRENT_USER, w.as_ptr()) };
    let after = is_gone(None, Some(&full));
    assert_eq!(before, Gone::No);
    assert_eq!(after, Gone::Yes);
    assert_eq!(is_gone(None, Some(r"HKLM\Software\WOW6432Node\disk-god-nonexistent-xyz")), Gone::Yes);
}

#[test]
fn msi_ui_flags_stripped() {
    let c = parse_command("MsiExec.exe /X{AB} /q /qn+ /qb!- -quiet -passive /norestart").unwrap();
    assert_eq!(c.args, "/X{AB} /norestart");
    assert_eq!(c.stripped, vec!["/q", "/qn+", "/qb!-", "-quiet", "-passive"]);
}

#[test]
fn is_gone_unknown_when_unchecked() {
    assert_eq!(is_gone(Some(Path::new("")), None), Gone::Unknown);
    assert_eq!(is_gone(None, Some("nobackslash")), Gone::Unknown);
}
