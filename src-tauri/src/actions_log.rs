//! Append-only `actions.log`: one JSON object per line, one line per finished cleanup.

use serde::Serialize;
use std::io::{self, Write};
use std::path::Path;

#[derive(Serialize, Clone, Default, Debug, PartialEq, Eq)]
pub struct SkipCounts {
    pub in_use: u32,
    pub denied: u32,
    pub link: u32,
    pub virtual_disk: u32,
    pub other: u32,
}

#[derive(Serialize)]
pub struct LogItem {
    pub key: String,
    pub name: String,
    pub group: String,
    pub roots: Vec<String>,
    pub files_deleted: u64,
    /// Empty folders that could not be removed.
    pub left_dirs: u64,
    pub freed: u64,
    pub skipped_by_reason: SkipCounts,
    /// At most 20 paths.
    pub skipped_sample: Vec<String>,
}

#[derive(Serialize)]
pub struct LogEntry {
    /// RFC3339, UTC.
    pub at: String,
    /// "cleanup" | "uninstall" | "restore"
    pub kind: &'static str,
    pub app_version: String,
    pub stopped: bool,
    pub items: Vec<LogItem>,
}

#[derive(Serialize)]
pub struct UninstallLog {
    pub at: String,
    /// always "uninstall"
    pub kind: &'static str,
    pub app_version: String,
    pub key: String,
    pub name: String,
    pub backup_path: Option<String>,
    /// What was actually run (exe + args as launched, or the URI); never the stripped flags.
    pub command: String,
    pub stripped: Vec<String>,
    pub exit_code: Option<u32>,
    /// Folder check only (None when unknown or not applicable).
    pub install_dir_gone: Option<bool>,
    pub outcome: String,
    /// Launch error text (outcome "launch_failed").
    pub error: Option<String>,
}

#[derive(Serialize)]
pub struct RestoreLog {
    pub at: String,
    /// always "restore"
    pub kind: &'static str,
    pub app_version: String,
    pub backup_path: String,
    pub targets: Vec<String>,
    pub files: u64,
    /// At most 20 entries; `failures_total` is the real count.
    pub failures: Vec<String>,
    pub failures_total: usize,
}

pub fn append<T: Serialize>(path: &Path, entry: &T) -> io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let mut line = serde_json::to_string(entry)?;
    line.push('\n');
    std::fs::OpenOptions::new().create(true).append(true).open(path)?.write_all(line.as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;

    pub fn entry(n: u64) -> LogEntry {
        LogEntry {
            at: "2026-01-01T00:00:00Z".into(),
            kind: "cleanup",
            app_version: "0.5.0".into(),
            stopped: false,
            items: vec![LogItem { key: "k".into(), name: "n".into(), group: "removable".into(), roots: vec!["C:/x".into()], files_deleted: n, left_dirs: 0, freed: 9, skipped_by_reason: SkipCounts::default(), skipped_sample: vec![] }],
        }
    }

    #[test]
    fn log_kinds() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("actions.log");
        append(&p, &entry(1)).unwrap();
        let u = UninstallLog { at: "t".into(), kind: "uninstall", app_version: "v".into(), key: "app:x".into(), name: "X".into(), backup_path: None, command: "u.exe".into(), stripped: vec!["/S".into()], exit_code: Some(0), install_dir_gone: Some(true), outcome: "gone".into(), error: None };
        append(&p, &u).unwrap();
        let r = RestoreLog { at: "t".into(), kind: "restore", app_version: "v".into(), backup_path: "b".into(), targets: vec!["t".into()], files: 2, failures: vec![], failures_total: 0 };
        append(&p, &r).unwrap();
        let text = std::fs::read_to_string(&p).unwrap();
        let v: Vec<serde_json::Value> = text.lines().map(|l| serde_json::from_str(l).unwrap()).collect();
        assert_eq!(v.iter().map(|x| x["kind"].as_str().unwrap()).collect::<Vec<_>>(), ["cleanup", "uninstall", "restore"]);
        assert_eq!(v[1]["stripped"][0], "/S");
        assert_eq!(v[1]["exit_code"], 0);
        assert_eq!(v[1]["install_dir_gone"], true);
        assert_eq!(v[2]["files"], 2);
    }

    #[test]
    fn log_appends_one_json_line() {
        let d = std::env::temp_dir().join(format!("dg-t4-log-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        let p = d.join("sub").join("actions.log");
        append(&p, &entry(1)).unwrap();
        append(&p, &entry(2)).unwrap();
        let text = std::fs::read_to_string(&p).unwrap();
        let lines: Vec<_> = text.lines().collect();
        assert_eq!(lines.len(), 2);
        let v: Vec<serde_json::Value> = lines.iter().map(|l| serde_json::from_str(l).unwrap()).collect();
        assert_eq!((v[0]["items"][0]["files_deleted"].as_u64(), v[1]["items"][0]["files_deleted"].as_u64()), (Some(1), Some(2)));
        assert_eq!(v[0]["at"], "2026-01-01T00:00:00Z");
        assert_eq!(v[0]["kind"], "cleanup");
        let _ = std::fs::remove_dir_all(&d);
    }
}
