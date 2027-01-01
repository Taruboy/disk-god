use crate::normalize_drive;
use std::os::windows::ffi::OsStrExt;
use windows_sys::Win32::Foundation::{CloseHandle, GetLastError};
use windows_sys::Win32::Security::{GetTokenInformation, TokenElevation, TOKEN_ELEVATION, TOKEN_QUERY};
use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
use windows_sys::Win32::UI::Shell::ShellExecuteW;
use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

const ERROR_CANCELLED: u32 = 1223;

pub fn is_elevated() -> bool {
    unsafe {
        let mut token = std::ptr::null_mut();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
            return false;
        }
        let mut e = TOKEN_ELEVATION { TokenIsElevated: 0 };
        let mut len = 0u32;
        let ok = GetTokenInformation(
            token,
            TokenElevation,
            &mut e as *mut _ as *mut _,
            std::mem::size_of::<TOKEN_ELEVATION>() as u32,
            &mut len,
        );
        CloseHandle(token);
        ok != 0 && e.TokenIsElevated != 0
    }
}

/// `["exe", "--scan", "c"]` -> `Some("C:\\")`; anything else -> None.
pub fn parse_startup_scan(args: &[String]) -> Option<String> {
    match args {
        [_, flag, drive] if flag == "--scan" => normalize_drive(drive).ok(),
        _ => None,
    }
}

pub fn relaunch_error_message(code: u32) -> String {
    if code == ERROR_CANCELLED {
        "관리자 권한 요청이 취소되었습니다".into()
    } else {
        format!("관리자 권한으로 다시 실행하지 못했습니다 (코드 {code})")
    }
}

fn wide(s: &std::ffi::OsStr) -> Vec<u16> {
    s.encode_wide().chain(Some(0)).collect()
}

/// ShellExecute reports failure either via GetLastError or, when that is 0, via its own return code (<= 32).
fn failure_code(last_error: u32, ret: usize) -> u32 {
    if last_error != 0 { last_error } else { ret as u32 }
}

/// Shows the UAC prompt (owned by window `owner`, an HWND as isize) and starts a new elevated
/// instance scanning `drive` (already normalized).
pub fn relaunch_as_admin(drive: &str, owner: isize) -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let params = wide(format!("--scan {drive}").as_ref());
    let verb = wide("runas".as_ref());
    let file = wide(exe.as_os_str());
    let r = unsafe {
        ShellExecuteW(owner as _, verb.as_ptr(), file.as_ptr(), params.as_ptr(), std::ptr::null(), SW_SHOWNORMAL)
    } as usize;
    if r <= 32 {
        let last = unsafe { GetLastError() };
        return Err(relaunch_error_message(failure_code(last, r)));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn v(a: &[&str]) -> Vec<String> {
        a.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn startup_arg_parsing() {
        assert_eq!(parse_startup_scan(&v(&["exe", "--scan", "c"])), Some("C:\\".into()));
        assert_eq!(parse_startup_scan(&v(&["exe", "--scan", r"C:\Users"])), None);
        assert_eq!(parse_startup_scan(&v(&["exe", "--scan"])), None);
        assert_eq!(parse_startup_scan(&v(&["exe"])), None);
        assert_eq!(parse_startup_scan(&v(&["exe", "--other", "x"])), None);
    }

    #[test]
    fn relaunch_cancel_maps_to_message() {
        assert_eq!(relaunch_error_message(1223), "관리자 권한 요청이 취소되었습니다");
        assert_eq!(relaunch_error_message(5), "관리자 권한으로 다시 실행하지 못했습니다 (코드 5)");
    }

    #[test]
    fn failure_code_falls_back_to_return_value() {
        assert_eq!(failure_code(1223, 5), 1223);
        assert_eq!(failure_code(0, 5), 5);
    }
}
