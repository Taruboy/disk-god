//! 소유자의 공식 제거 방법을 찾고, 등록된 명령을 해석해 눈에 보이게 실행한 뒤 사라졌는지 확인한다.
//! 무인 옵션은 항상 뺀다: 사용자가 제거 프로그램 창에서 직접 진행한다.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use windows_sys::Win32::Foundation::{CloseHandle, ERROR_CANCELLED, ERROR_FILE_NOT_FOUND, ERROR_SUCCESS, WAIT_OBJECT_0, WAIT_TIMEOUT};
use windows_sys::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE};
use windows_sys::Win32::System::Registry::{RegCloseKey, RegOpenKeyExW, HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ, KEY_WOW64_64KEY};
use windows_sys::Win32::System::Threading::{GetExitCodeProcess, WaitForSingleObject};
use windows_sys::Win32::UI::Shell::{ShellExecuteExW, SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW};
use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

use crate::attribution::inventory::{SRC_STEAM, SRC_XBOX};
use crate::attribution::Owner;

#[derive(Clone, Debug)]
pub struct UninstallCommand {
    pub exe: PathBuf,
    pub args: String,
    /// 뺀 무인 옵션 (나타난 그대로).
    pub stripped: Vec<String>,
}

#[derive(Clone, Debug)]
pub enum UninstallMethod {
    Command(UninstallCommand),
    SteamUri(u32),
    WindowsApps,
}

const SILENT: [&str; 8] = ["/s", "/silent", "/verysilent", "/quiet", "/qn", "/passive", "-silent", "--silent"];
const NO_FILE: &str = "제거 프로그램 파일이 없습니다";

pub fn method_for(owner: &Owner) -> Result<UninstallMethod, &'static str> {
    if !crate::usage::eligible(owner) {
        return Err("제거 대상이 아닙니다");
    }
    if owner.app_source == Some(SRC_STEAM) {
        if let Some(id) = owner.steam_appid {
            return Ok(UninstallMethod::SteamUri(id));
        }
    }
    if owner.app_source == Some(SRC_XBOX) {
        return Ok(UninstallMethod::WindowsApps);
    }
    match &owner.uninstall {
        Some(raw) => parse_command(raw).map(UninstallMethod::Command),
        None => Err("제거 방법을 찾지 못했습니다 · Windows 설정 > 앱에서 지워 주세요"),
    }
}

/// Splits on whitespace outside double quotes, keeping each token's original text.
fn tokens(s: &str) -> Vec<&str> {
    let (mut out, mut start, mut q) = (Vec::new(), None, false);
    for (i, c) in s.char_indices() {
        if c == '"' {
            q = !q;
        }
        match (c.is_whitespace() && !q, start) {
            (true, Some(st)) => {
                out.push(&s[st..i]);
                start = None;
            }
            (false, None) => start = Some(i),
            _ => {}
        }
    }
    if let Some(st) = start {
        out.push(&s[st..]);
    }
    out
}

fn system_dir() -> PathBuf {
    PathBuf::from(std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into())).join("System32")
}

pub fn parse_command(raw: &str) -> Result<UninstallCommand, &'static str> {
    let raw = raw.trim();
    let (mut exe, rest): (PathBuf, &str) = if let Some(r) = raw.strip_prefix('"') {
        let end = r.find('"').ok_or(NO_FILE)?;
        (PathBuf::from(&r[..end]), &r[end + 1..])
    } else {
        let first = raw.split_whitespace().next().unwrap_or("");
        if matches!(first.to_lowercase().as_str(), "msiexec" | "msiexec.exe") {
            (PathBuf::from(first), &raw[first.len()..])
        } else {
            // longest prefix ending in ".exe" (followed by whitespace/end) that is an existing file
            let lower = raw.to_ascii_lowercase();
            let best = lower
                .match_indices(".exe")
                .map(|(i, _)| i + 4)
                .filter(|&e| raw.is_char_boundary(e) && raw[e..].chars().next().map_or(true, char::is_whitespace))
                .filter(|&e| Path::new(&raw[..e]).is_file())
                .max()
                .ok_or(NO_FILE)?;
            (PathBuf::from(&raw[..best]), &raw[best..])
        }
    };
    let is_msi = exe.file_stem().map_or(false, |s| s.to_string_lossy().eq_ignore_ascii_case("msiexec"));
    if is_msi && exe.components().count() == 1 {
        exe = system_dir().join("msiexec.exe");
    }
    if !exe.is_file() {
        return Err(NO_FILE);
    }
    let (mut kept, mut stripped) = (Vec::new(), Vec::new());
    for t in tokens(rest) {
        let lt = t.to_ascii_lowercase();
        // R7: msiexec UI-level flags (/q, /qn+, /qb!-, -quiet, -passive) also hide the uninstaller from the user
        let msi_quiet = is_msi && (lt.starts_with("/q") || lt.starts_with("-q") || lt == "-passive");
        if SILENT.contains(&lt.as_str()) || msi_quiet {
            stripped.push(t.to_string());
        } else if is_msi && t.len() > 2 && t.is_char_boundary(2) && t[..2].eq_ignore_ascii_case("/i") && t[2..].starts_with('{') {
            kept.push(format!("/X{}", &t[2..]));
        } else {
            kept.push(t.to_string());
        }
    }
    Ok(UninstallCommand { exe, args: kept.join(" "), stripped })
}

#[derive(Debug)]
pub enum RunOutcome {
    Exited(u32),
    Launched,
    UacCancelled,
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

pub fn run(method: &UninstallMethod, stop_waiting: &AtomicBool) -> io::Result<RunOutcome> {
    let hr = unsafe { CoInitializeEx(std::ptr::null(), (COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) as u32) };
    let out = run_inner(method, stop_waiting);
    if hr == 0 || hr == 1 {
        unsafe { CoUninitialize() };
    }
    out
}

fn run_inner(method: &UninstallMethod, stop_waiting: &AtomicBool) -> io::Result<RunOutcome> {
    let (file, params, wait) = match method {
        UninstallMethod::Command(c) => (wide(&c.exe.to_string_lossy()), wide(&c.args), true),
        UninstallMethod::SteamUri(id) => (wide(&format!("steam://uninstall/{id}")), wide(""), false),
        UninstallMethod::WindowsApps => (wide("ms-settings:appsfeatures"), wide(""), false),
    };
    let mut info: SHELLEXECUTEINFOW = unsafe { std::mem::zeroed() };
    info.cbSize = std::mem::size_of::<SHELLEXECUTEINFOW>() as u32;
    info.fMask = SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC;
    info.lpFile = file.as_ptr();
    info.lpParameters = params.as_ptr();
    info.nShow = SW_SHOWNORMAL;
    if unsafe { ShellExecuteExW(&mut info) } == 0 {
        let err = io::Error::last_os_error();
        return if err.raw_os_error() == Some(ERROR_CANCELLED as i32) { Ok(RunOutcome::UacCancelled) } else { Err(err) };
    }
    let h = info.hProcess;
    if h.is_null() {
        return Ok(RunOutcome::Launched);
    }
    if !wait {
        unsafe { CloseHandle(h) };
        return Ok(RunOutcome::Launched);
    }
    let out = loop {
        match unsafe { WaitForSingleObject(h, 200) } {
            WAIT_OBJECT_0 => {
                let mut code = 0u32;
                if unsafe { GetExitCodeProcess(h, &mut code) } == 0 {
                    let e = io::Error::last_os_error();
                    unsafe { CloseHandle(h) };
                    return Err(e);
                }
                break RunOutcome::Exited(code);
            }
            WAIT_TIMEOUT => {
                if stop_waiting.load(Ordering::Relaxed) {
                    break RunOutcome::Launched;
                }
            }
            _ => {
                let e = io::Error::last_os_error();
                unsafe { CloseHandle(h) };
                return Err(e);
            }
        }
    };
    unsafe { CloseHandle(h) };
    Ok(out)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Gone {
    Yes,
    No,
    Unknown,
}

pub fn is_gone(install_dir: Option<&Path>, uninstall_key: Option<&str>) -> Gone {
    if let Some(d) = install_dir {
        if d.as_os_str().is_empty() {
            return Gone::Unknown;
        }
        return match d.try_exists() {
            Ok(true) => Gone::No,
            Ok(false) => Gone::Yes,
            Err(_) => Gone::Unknown,
        };
    }
    let Some(k) = uninstall_key else { return Gone::Unknown };
    let (hive, sub): (HKEY, &str) = match k.split_once(std::path::MAIN_SEPARATOR) {
        Some((h, s)) if h.eq_ignore_ascii_case("HKCU") => (HKEY_CURRENT_USER, s),
        Some((h, s)) if h.eq_ignore_ascii_case("HKLM") => (HKEY_LOCAL_MACHINE, s),
        _ => return Gone::Unknown,
    };
    // WOW6432Node paths are opened as written; other HKLM keys in the 64-bit view so the answer is build-independent
    let view = if hive == HKEY_LOCAL_MACHINE && !sub.to_ascii_lowercase().contains("wow6432node") { KEY_WOW64_64KEY } else { 0 };
    let mut h: HKEY = std::ptr::null_mut();
    let rc = unsafe { RegOpenKeyExW(hive, wide(sub).as_ptr(), 0, KEY_READ | view, &mut h) };
    match rc {
        ERROR_SUCCESS => {
            unsafe { RegCloseKey(h) };
            Gone::No
        }
        ERROR_FILE_NOT_FOUND => Gone::Yes,
        _ => Gone::Unknown,
    }
}
