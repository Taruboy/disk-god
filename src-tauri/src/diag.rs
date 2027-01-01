//! Local diagnostic log `%APPDATA%\disk-god\disk-god.log`: one masked line per event, rotated to `.log.1` past 1 MB.
//! Never sent anywhere. Logging never fails or panics the caller. `actions.log` is separate and unmasked.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

const LOG: &str = "disk-god.log";
const LOG1: &str = "disk-god.log.1";
const MAX: u64 = 1024 * 1024;

/// Who to hide: built once from the environment and the profile folder list.
pub struct Masker {
    pub(crate) profile: Option<String>,
    pub(crate) onedrive: Vec<String>,
    pub(crate) user: Option<String>,
    pub(crate) other_users: Vec<String>,
}

impl Masker {
    fn from_env() -> Masker {
        let var = |k: &str| std::env::var(k).ok().map(|v| v.trim_end_matches(['\\', '/']).to_string()).filter(|v| !v.is_empty());
        let profile = var("USERPROFILE");
        let mut onedrive: Vec<String> = ["OneDrive", "OneDriveConsumer", "OneDriveCommercial"].into_iter().filter_map(var).collect();
        onedrive.sort();
        onedrive.dedup();
        // every profile folder next to ours (`C:\Users\*`), ours included: its name can differ from USERNAME
        const SKIP: [&str; 6] = ["public", "default", "default user", "all users", "temp", "defaultuser0"];
        let other_users = profile
            .as_deref()
            .and_then(|p| Path::new(p).parent())
            .and_then(|users| std::fs::read_dir(users).ok())
            .into_iter()
            .flatten()
            .flatten()
            .filter(|e| e.path().is_dir())
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .filter(|n| !SKIP.contains(&n.to_lowercase().as_str()))
            .collect();
        Masker { profile, onedrive, user: var("USERNAME"), other_users }
    }
}

pub(crate) fn masker() -> &'static Masker {
    static M: OnceLock<Masker> = OnceLock::new();
    M.get_or_init(Masker::from_env)
}

/// Characters that end a path segment (separators and what Windows forbids in names).
fn is_delim(c: char) -> bool {
    matches!(c, '\\' | '/' | ':' | '"' | '<' | '>' | '|' | '*' | '?') || c.is_control()
}

fn ceq(a: char, b: char) -> bool {
    a == b || (matches!(a, '\\' | '/') && matches!(b, '\\' | '/')) || a.to_lowercase().eq(b.to_lowercase())
}

fn eq_ci(a: &str, b: &str) -> bool {
    a.chars().count() == b.chars().count() && a.chars().zip(b.chars()).all(|(x, y)| ceq(x, y))
}

/// `name`, or its 8.3 short form `name~N` (also the 6-character prefix Windows uses for longer names).
/// Short names drop spaces and dots: `John Smith` -> `JOHNSM~1`.
fn is_user_segment(seg: &str, names: &[&str]) -> bool {
    let short = seg.rsplit_once('~').filter(|(_, n)| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit())).map(|(h, _)| h);
    names.iter().filter(|n| !n.is_empty()).any(|n| {
        let stem: String = n.chars().filter(|c| !matches!(c, ' ' | '.')).collect();
        let six: String = stem.chars().take(6).collect();
        eq_ci(seg, n) || short.is_some_and(|h| eq_ci(h, n) || eq_ci(h, &stem) || (stem.chars().count() > 6 && eq_ci(h, &six)))
    })
}

/// Profile path -> `%USERPROFILE%`, OneDrive root -> `%OneDrive%`, any path segment that is a user name -> `<user>`.
/// Case-insensitive; names match whole segments only, never inside other words.
pub fn mask(m: &Masker, s: &str) -> String {
    // 1) whole roots, longest first (OneDrive usually sits inside the profile)
    let mut roots: Vec<(Vec<char>, &str)> = m.onedrive.iter().map(|p| (p.chars().collect(), "%OneDrive%")).collect();
    roots.extend(m.profile.iter().map(|p| (p.chars().collect(), "%USERPROFILE%")));
    roots.retain(|(r, _)| !r.is_empty());
    roots.sort_by_key(|(r, _)| std::cmp::Reverse(r.len()));
    let c: Vec<char> = s.chars().collect();
    let mut out = String::with_capacity(s.len());
    let mut i = 0;
    'scan: while i < c.len() {
        if i == 0 || !c[i - 1].is_alphanumeric() {
            for (r, tag) in &roots {
                let end = i + r.len();
                let fits = end <= c.len() && c[i..end].iter().zip(r).all(|(&a, &b)| ceq(a, b));
                // the root must end there: `C:\Users\minsu` is not `C:\Users\minsux`
                if fits && c.get(end).is_none_or(|&n| !(n.is_alphanumeric() || matches!(n, '_' | '-' | '~'))) {
                    out.push_str(tag);
                    i = end;
                    continue 'scan;
                }
            }
        }
        out.push(c[i]);
        i += 1;
    }
    // 2) user-name segments
    let names: Vec<&str> = m.user.iter().chain(&m.other_users).map(String::as_str).collect();
    let mut res = String::with_capacity(out.len());
    let mut seg = String::new();
    // after `\` or `/` a path segment also ends at whitespace or trailing punctuation (`D:\minsu 1.00 GB`, `D:\minsu.`);
    // elsewhere only whole segments count, so prose like "a file was not found" stays as is
    // names can contain spaces (`John Smith 1.00 GB`): try every prefix ending at whitespace and the whole segment,
    // longest first
    let flush = |res: &mut String, seg: &mut String, after_sep: bool| {
        let head = match after_sep {
            true => seg
                .char_indices()
                .filter(|(_, c)| c.is_whitespace())
                .map(|(i, _)| i)
                .chain([seg.len()])
                .rev()
                .map(|e| seg[..e].trim_end_matches(['.', ',', ';', ')', ']', '}', '\'', '!']))
                .find(|h| is_user_segment(h, &names)),
            false => Some(seg.as_str()).filter(|h| is_user_segment(h, &names)),
        }
        .map(str::len);
        match head {
            Some(n) => {
                res.push_str("<user>");
                res.push_str(&seg[n..]);
            }
            None => res.push_str(seg),
        }
        seg.clear();
    };
    let mut after_sep = false;
    for ch in out.chars() {
        if is_delim(ch) {
            flush(&mut res, &mut seg, after_sep);
            res.push(ch);
            after_sep = matches!(ch, '\\' | '/');
        } else {
            seg.push(ch);
        }
    }
    flush(&mut res, &mut seg, after_sep);
    res
}

pub(crate) fn log_dir() -> Option<PathBuf> {
    Some(PathBuf::from(std::env::var_os("APPDATA")?).join("disk-god"))
}

/// `2026-12-16T09:05:01`, local time.
fn now_local() -> String {
    use windows_sys::Win32::Foundation::SYSTEMTIME;
    // SAFETY: SYSTEMTIME is plain data; GetLocalTime only fills the out-parameter.
    let mut t: SYSTEMTIME = unsafe { std::mem::zeroed() };
    unsafe { windows_sys::Win32::System::SystemInformation::GetLocalTime(&mut t) };
    format!("{:04}-{:02}-{:02}T{:02}:{:02}:{:02}", t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond)
}

/// Appends one masked line to `%APPDATA%\disk-god\disk-god.log`. IO errors are dropped.
pub fn log_line(kind: &str, msg: &str) {
    if let Some(d) = log_dir() {
        write_line(&d, masker(), kind, msg, true);
    }
}

/// Rotate + append under one lock, so two writers can't both rotate and drop the old `.log.1`.
/// `wait: false` (panic hook): never block; if this thread panicked while holding the lock, write unlocked instead of deadlocking.
fn write_line(dir: &Path, m: &Masker, kind: &str, msg: &str, wait: bool) {
    static W: Mutex<()> = Mutex::new(());
    let _g = if wait { Some(W.lock().unwrap_or_else(|e| e.into_inner())) } else { W.try_lock().ok() };
    let p = dir.join(LOG);
    let _ = std::fs::create_dir_all(dir);
    if std::fs::metadata(&p).is_ok_and(|x| x.len() > MAX) {
        let _ = std::fs::rename(&p, dir.join(LOG1)); // replaces the old .log.1: one file kept
    }
    // mask first (line breaks end segments), then keep it to one line
    let text: String = mask(m, msg).chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&p) {
        let _ = f.write_all(format!("{} [{kind}] {text}\n", now_local()).as_bytes());
    }
}

/// The last `n` error/panic lines, oldest first, from `.log.1` then `.log`.
pub fn recent_errors(n: usize) -> Vec<String> {
    log_dir().map(|d| recent_errors_in(&d, n)).unwrap_or_default()
}

fn recent_errors_in(dir: &Path, n: usize) -> Vec<String> {
    let mut v: Vec<String> = [LOG1, LOG]
        .iter()
        .filter_map(|f| std::fs::read(dir.join(f)).ok())
        .flat_map(|b| String::from_utf8_lossy(&b).lines().map(str::to_owned).collect::<Vec<_>>())
        .filter(|l| l.split_once(' ').is_some_and(|(_, r)| r.starts_with("[error] ") || r.starts_with("[panic] ")))
        .collect();
    v.split_off(v.len().saturating_sub(n))
}

/// Logs every panic (message and location), then runs the previous hook.
pub fn install_panic_hook() {
    masker(); // built here, not first inside the hook
    install_hook_to(log_dir());
}

fn install_hook_to(dir: Option<PathBuf>) {
    let prev = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        if let Some(d) = &dir {
            write_line(d, masker(), "panic", &panic_text(info), false);
        }
        prev(info);
    }));
}

fn panic_text(info: &std::panic::PanicHookInfo<'_>) -> String {
    let p = info.payload();
    let msg = p.downcast_ref::<&str>().copied().or_else(|| p.downcast_ref::<String>().map(String::as_str)).unwrap_or("(no message)");
    match info.location() {
        Some(l) => format!("{msg} at {}:{}:{}", l.file(), l.line(), l.column()),
        None => msg.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn m(profile: Option<&str>, onedrive: &[&str], user: &str, others: &[&str]) -> Masker {
        Masker {
            profile: profile.map(Into::into),
            onedrive: onedrive.iter().map(|s| s.to_string()).collect(),
            user: Some(user.into()),
            other_users: others.iter().map(|s| s.to_string()).collect(),
        }
    }

    fn read(p: &Path) -> String {
        std::fs::read_to_string(p).unwrap()
    }

    #[test]
    fn mask_profile_onedrive_user_segments() {
        let k = m(Some(r"C:\Users\minsu"), &[r"C:\Users\minsu\OneDrive"], "minsu", &["other"]);
        assert_eq!(mask(&k, r"C:\Users\minsu\x"), r"%USERPROFILE%\x");
        assert_eq!(mask(&k, r"C:\Users\minsu"), r"%USERPROFILE%");
        assert_eq!(mask(&k, r"C:\Users\minsu\OneDrive"), r"%OneDrive%");
        assert_eq!(mask(&k, r"C:\Users\minsu\OneDrive\문서\a"), r"%OneDrive%\문서\a");
        assert_eq!(mask(&k, r"D:\minsu\a"), r"D:\<user>\a");
        assert_eq!(mask(&k, r"C:\USERS\MINSU~1\b"), r"C:\USERS\<user>\b");
        assert_eq!(mask(&k, r"C:\Users\other\c"), r"C:\Users\<user>\c");
        assert_eq!(mask(&k, r"c:/users/MINSU/x"), r"%USERPROFILE%/x");
        // inside an error message, quoted
        assert_eq!(mask(&k, r#"열 수 없음: "C:\Users\minsu\a b\c.txt" (거부)"#), r#"열 수 없음: "%USERPROFILE%\a b\c.txt" (거부)"#);
        // a longer name that only starts with the user name is someone else's folder
        assert_eq!(mask(&k, r"C:\Users\minsux\y"), r"C:\Users\minsux\y");
    }

    #[test]
    fn mask_user_segment_ends_at_space_or_trailing_punct() {
        let k = m(None, &[], "minsu", &[]);
        assert_eq!(mask(&k, r"D:\minsu 1.00 GB"), r"D:\<user> 1.00 GB");
        assert_eq!(mask(&k, r"D:\minsu."), r"D:\<user>.");
        assert_eq!(mask(&k, r"스캔 대상 D:\minsu · 2026-12-16T01:00:00Z"), r"스캔 대상 D:\<user> · 2026-12-16T01:00:00Z");
        assert_eq!(mask(&k, r"(D:\minsu), D:\MINSU~1; x"), r"(D:\<user>), D:\<user>; x");
        assert_eq!(mask(&k, r"'D:\minsu'"), r"'D:\<user>'");
        assert_eq!(mask(&k, r"D:\minsu2\x"), r"D:\minsu2\x");
        assert_eq!(mask(&k, r"D:\minsu.old\x"), r"D:\minsu.old\x");
        let k = m(None, &[], "a", &[]);
        assert_eq!(mask(&k, r"C:\data\abc\x"), r"C:\data\abc\x");
        assert_eq!(mask(&k, "a file was not found"), "a file was not found");
    }

    /// Names with spaces: the longest prefix ending at a space (or the whole segment) that is a name gets masked.
    #[test]
    fn mask_user_names_with_spaces() {
        let k = m(None, &[], "John Smith", &["Jane Doe"]);
        assert_eq!(mask(&k, r"D:\John Smith\x"), r"D:\<user>\x");
        assert_eq!(mask(&k, r"D:\John Smith 1.00 GB"), r"D:\<user> 1.00 GB");
        assert_eq!(mask(&k, r"D:\john smith, x"), r"D:\<user>, x");
        assert_eq!(mask(&k, r"C:\Users\Jane Doe\AppData\x"), r"C:\Users\<user>\AppData\x");
        assert_eq!(mask(&k, r"C:\Users\Jane Doe 2.00 GB"), r"C:\Users\<user> 2.00 GB");
        // 8.3 short names drop spaces and dots
        assert_eq!(mask(&k, r"C:\USERS\JOHNSM~1\x"), r"C:\USERS\<user>\x");
        assert_eq!(mask(&k, r"C:\USERS\JANEDO~2\x"), r"C:\USERS\<user>\x");
        // still whole names only
        assert_eq!(mask(&k, r"D:\John Smithers\x"), r"D:\John Smithers\x");
        assert_eq!(mask(&k, r"D:\John\x"), r"D:\John\x");
    }

    #[test]
    fn mask_short_user_no_substring() {
        let k = m(None, &[], "a", &[]);
        assert_eq!(mask(&k, r"C:\data\a\x"), r"C:\data\<user>\x");
        assert_eq!(mask(&k, r"C:\data\abc\x"), r"C:\data\abc\x");
        assert_eq!(mask(&k, r"C:\data\A~2\x"), r"C:\data\<user>\x");
        assert_eq!(mask(&k, "a file was not found"), "a file was not found");
        let k = m(None, &[], "user", &[]);
        assert_eq!(mask(&k, r"D:\username\user\superuser"), r"D:\username\<user>\superuser");
    }

    #[test]
    fn log_line_is_masked_one_line_with_local_time() {
        let d = tempfile::tempdir().unwrap();
        let k = m(Some(r"C:\Users\minsu"), &[], "minsu", &[]);
        write_line(d.path(), &k, "error", "start_scan: C:\\Users\\minsu\\x\nsecond line", true);
        let text = read(&d.path().join(LOG));
        assert_eq!(text.lines().count(), 1);
        let (ts, rest) = text.trim_end().split_once(' ').unwrap();
        assert_eq!(rest, r"[error] start_scan: %USERPROFILE%\x second line");
        // 2026-12-16T09:05:01
        assert_eq!(ts.len(), 19, "{ts}");
        assert_eq!((&ts[4..5], &ts[10..11], &ts[13..14]), ("-", "T", ":"));
    }

    #[test]
    fn log_rotates_at_1mb() {
        let d = tempfile::tempdir().unwrap();
        let k = m(None, &[], "x", &[]);
        let msg = "y".repeat(1000);
        for _ in 0..1100 {
            write_line(d.path(), &k, "scan", &msg, true);
        }
        let old = std::fs::metadata(d.path().join(LOG1)).expect(".log.1 exists").len();
        let new = std::fs::metadata(d.path().join(LOG)).unwrap().len();
        assert!(old > MAX, "{old}");
        assert!(new < 200_000, "{new}");
        assert!(!d.path().join("disk-god.log.2").exists());
    }

    #[test]
    fn recent_errors_reads_both_files() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join(LOG1), "t1 [error] a\nt2 [start] version=x\nt3 [panic] b\n").unwrap();
        std::fs::write(d.path().join(LOG), "t4 [scan] start root=C:\\ [error] no\nt5 [error] c\n").unwrap();
        assert_eq!(recent_errors_in(d.path(), 10), ["t1 [error] a", "t3 [panic] b", "t5 [error] c"]);
        assert_eq!(recent_errors_in(d.path(), 2), ["t3 [panic] b", "t5 [error] c"]);
        assert!(recent_errors_in(&d.path().join("missing"), 5).is_empty());
    }

    #[test]
    fn panic_is_logged() {
        let d = tempfile::tempdir().unwrap();
        install_hook_to(Some(d.path().to_path_buf()));
        let r = std::panic::catch_unwind(|| panic!("diag-test-boom"));
        let _ = std::panic::take_hook(); // back to the default hook for the rest of the run
        assert!(r.is_err());
        let text = read(&d.path().join(LOG));
        let line = text.lines().find(|l| l.contains("diag-test-boom")).expect("panic line");
        assert!(line.contains(" [panic] diag-test-boom at "), "{line}");
        assert!(line.contains("diag.rs:"), "{line}");
    }
}
