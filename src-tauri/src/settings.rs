//! `%APPDATA%\disk-god\` holds the only files this app writes itself: `dismissed.json`, `settings.json` and the append-only
//! `actions.log`. The only user-data deletion is a cleanup the user approved (see `cleanup::execute`).

use std::collections::HashSet;
use std::io;
use std::path::{Path, PathBuf};

pub fn dismissed_path() -> Option<PathBuf> {
    Some(PathBuf::from(std::env::var_os("APPDATA")?).join("disk-god").join("dismissed.json"))
}

pub fn settings_path() -> Option<PathBuf> {
    Some(PathBuf::from(std::env::var_os("APPDATA")?).join("disk-god").join("settings.json"))
}

pub fn actions_log_path() -> Option<PathBuf> {
    Some(PathBuf::from(std::env::var_os("APPDATA")?).join("disk-god").join("actions.log"))
}

fn parse(bytes: &[u8]) -> Option<HashSet<String>> {
    let v: serde_json::Value = serde_json::from_slice(bytes).ok()?;
    v.get("dismissed")?.as_array()?.iter().map(|k| k.as_str().map(String::from)).collect()
}

fn sibling(path: &Path, suffix: &str) -> PathBuf {
    let mut n = path.file_name().unwrap_or_default().to_owned();
    n.push(suffix);
    path.with_file_name(n)
}

fn backup(path: &Path) -> io::Result<()> {
    std::fs::rename(path, sibling(path, ".bak"))
}

/// Shared by every settings file: tmp + rename write, and an existing unparseable file is moved to `.bak` first.
fn write_atomic(path: &Path, json: &str, parses: fn(&[u8]) -> bool) -> io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    if let Ok(old) = std::fs::read(path) {
        if !parses(&old) {
            backup(path)?;
        }
    }
    let tmp = sibling(path, ".tmp");
    std::fs::write(&tmp, json)?;
    std::fs::rename(&tmp, path).inspect_err(|_| {
        let _ = std::fs::remove_file(&tmp);
    })
}

fn parse_tour(bytes: &[u8]) -> Option<bool> {
    serde_json::from_slice::<serde_json::Value>(bytes).ok()?.get("tour_done")?.as_bool()
}

/// Result of reading a settings file. `Corrupt` was already renamed to `.bak`; `Unreadable` (exists, read failed,
/// e.g. locked) must never be overwritten by this run.
#[derive(Debug, PartialEq)]
pub enum Loaded<T> { Missing, Ok(T), Corrupt, Unreadable }

impl<T> Loaded<T> {
    /// Saving is safe unless the file exists but could not be read.
    pub fn writable(&self) -> bool { !matches!(self, Loaded::Unreadable) }
}

impl<T: Default> Loaded<T> {
    /// What the pre-A3 `load` returned: the value, or the default for every other state.
    pub fn value(self) -> T { if let Loaded::Ok(v) = self { v } else { T::default() } }
}

fn read_classified<T>(path: &Path, parse: fn(&[u8]) -> Option<T>) -> Loaded<T> {
    match std::fs::read(path) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Loaded::Missing,
        Err(_) => Loaded::Unreadable,
        Ok(bytes) => match parse(&bytes) {
            Some(v) => Loaded::Ok(v),
            None => {
                let _ = backup(path);
                Loaded::Corrupt
            }
        },
    }
}

/// Unparseable -> renamed to `.bak` (`Corrupt`; the tour just shows again).
pub fn load_tour_done(path: &Path) -> Loaded<bool> {
    read_classified(path, parse_tour)
}

pub fn save_tour_done(path: &Path, done: bool) -> io::Result<()> {
    write_atomic(path, &format!(r#"{{"version":1,"tour_done":{done}}}"#), |b| parse_tour(b).is_some())
}

/// Unparseable (incl. invalid UTF-8) -> renamed to `.bak` (`Corrupt`).
/// If the backup rename fails, `save` retries it before writing, so a corrupt file is never clobbered.
pub fn load(path: &Path) -> Loaded<HashSet<String>> {
    read_classified(path, parse)
}

/// Writes `dismissed.json.tmp` next to the target, then renames over it.
/// An existing file that does not parse is moved to `.bak` first; if that fails, nothing is written.
pub fn save(path: &Path, keys: &HashSet<String>) -> io::Result<()> {
    let mut sorted: Vec<_> = keys.iter().collect();
    sorted.sort();
    // json! would reorder keys alphabetically; keep "version" first.
    let json = format!(r#"{{"version":1,"dismissed":{}}}"#, serde_json::to_string(&sorted)?);
    write_atomic(path, &json, |b| parse(b).is_some())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("dg-t4-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    #[test]
    fn round_trip() {
        let d = tmp("rt");
        let p = d.join("sub").join("dismissed.json");
        let keys: HashSet<String> = ["b", "a"].map(String::from).into();
        save(&p, &keys).unwrap();
        assert_eq!(load(&p).value(), keys);
        assert_eq!(std::fs::read_to_string(&p).unwrap(), r#"{"version":1,"dismissed":["a","b"]}"#);
        assert!(!p.with_file_name("dismissed.json.tmp").exists());
        save(&p, &HashSet::new()).unwrap();
        assert!(load(&p).value().is_empty());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn missing_file_is_empty() {
        assert!(load(&tmp("missing").join("dismissed.json")).value().is_empty());
    }

    #[test]
    fn corrupt_file_is_backed_up() {
        let d = tmp("bad");
        std::fs::create_dir_all(&d).unwrap();
        let p = d.join("dismissed.json");
        std::fs::write(&p, "{oops").unwrap();
        assert!(load(&p).value().is_empty());
        assert!(d.join("dismissed.json.bak").exists());
        assert!(!p.exists());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn invalid_utf8_is_backed_up() {
        let d = tmp("utf8");
        std::fs::create_dir_all(&d).unwrap();
        let p = d.join("dismissed.json");
        std::fs::write(&p, [0xff, 0xfe, 0x00, 0x80]).unwrap();
        assert!(load(&p).value().is_empty());
        assert_eq!(std::fs::read(d.join("dismissed.json.bak")).unwrap(), [0xff, 0xfe, 0x00, 0x80]);
        assert!(!p.exists());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn save_over_corrupt_file_keeps_backup() {
        let d = tmp("guard");
        std::fs::create_dir_all(&d).unwrap();
        let p = d.join("dismissed.json");
        std::fs::write(&p, "{oops").unwrap();
        let keys: HashSet<String> = ["a"].map(String::from).into();
        save(&p, &keys).unwrap();
        assert_eq!(std::fs::read_to_string(d.join("dismissed.json.bak")).unwrap(), "{oops");
        assert_eq!(load(&p).value(), keys);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn settings_round_trip() {
        let d = tmp("set-rt");
        let p = d.join("sub").join("settings.json");
        assert!(!load_tour_done(&p).value());
        save_tour_done(&p, true).unwrap();
        assert!(load_tour_done(&p).value());
        assert_eq!(std::fs::read_to_string(&p).unwrap(), r#"{"version":1,"tour_done":true}"#);
        assert!(!p.with_file_name("settings.json.tmp").exists());
        save_tour_done(&p, false).unwrap();
        assert!(!load_tour_done(&p).value());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn corrupt_settings_starts_fresh() {
        let d = tmp("set-bad");
        std::fs::create_dir_all(&d).unwrap();
        let p = d.join("settings.json");
        std::fs::write(&p, "{oops").unwrap();
        assert!(!load_tour_done(&p).value());
        assert!(d.join("settings.json.bak").exists());
        assert!(!p.exists());
        // writing over a corrupt file keeps the backup too
        std::fs::write(&p, "{oops2").unwrap();
        save_tour_done(&p, true).unwrap();
        assert_eq!(std::fs::read_to_string(d.join("settings.json.bak")).unwrap(), "{oops2");
        assert!(load_tour_done(&p).value());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn load_states() {
        let d = tmp("states");
        std::fs::create_dir_all(&d).unwrap();
        let (p, s) = (d.join("dismissed.json"), d.join("settings.json"));
        assert_eq!(load(&p), Loaded::Missing);
        assert_eq!(load_tour_done(&s), Loaded::Missing);
        save(&p, &["a"].map(String::from).into()).unwrap();
        save_tour_done(&s, true).unwrap();
        assert_eq!(load(&p), Loaded::Ok(["a"].map(String::from).into()));
        assert_eq!(load_tour_done(&s), Loaded::Ok(true));
        std::fs::write(&p, "{oops").unwrap();
        std::fs::write(&s, "{oops").unwrap();
        assert_eq!(load(&p), Loaded::Corrupt);
        assert_eq!(load_tour_done(&s), Loaded::Corrupt);
        let _ = std::fs::remove_dir_all(&d);
    }
}
