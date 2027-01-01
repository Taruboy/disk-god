//! Uninstall-with-backup and settings-restore commands. The method that runs always comes from
//! `method_for(owner)` on an owner of the current scan; the UI only ever passes an owner id/key or a backup path.

use crate::actions_log::{self, RestoreLog, UninstallLog};
use crate::state::AppState;
use crate::{elevation, settings};
use disk_god_core::attribution::inventory::SRC_RIOT;
use disk_god_core::attribution::{Attribution, Owner};
use disk_god_core::backup::{self, BackupError, Flow, Listed, Manifest};
use disk_god_core::scan::Scan;
use disk_god_core::uninstall::{self, Gone, RunOutcome, UninstallMethod};
use serde::Serialize;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::time::SystemTime;
use tauri::{AppHandle, Emitter, State};

const NO_SCAN: &str = "스캔 결과가 없습니다";
const NO_DOCS: &str = "문서 폴더를 찾을 수 없어 백업할 수 없습니다";

/// Known Folder Documents + `disk-god\backups`. The only place the root is resolved.
fn backups_root() -> Option<PathBuf> {
    use windows_sys::Win32::UI::Shell::FOLDERID_Documents;
    disk_god_core::attribution::known_folder(&FOLDERID_Documents).map(|d| d.join("disk-god").join("backups"))
}

/// Canonical `path` when it is `root` or inside it (component-wise, links and `..` resolved); else None.
fn contained(root: &Path, path: &Path) -> Option<PathBuf> {
    let (r, p) = (root.canonicalize().ok()?, path.canonicalize().ok()?);
    p.starts_with(&r).then_some(p)
}

/// Explorer rejects the verbatim prefix: `\\?\X:\a` -> `X:\a`, `\\?\UNC\s\a` -> `\\s\a`; anything else unchanged.
fn display_path(p: &Path) -> PathBuf {
    let s = p.to_string_lossy();
    if let Some(r) = s.strip_prefix(r"\\?\UNC\") {
        return PathBuf::from(format!(r"\\{r}"));
    }
    match s.strip_prefix(r"\\?\") {
        Some(r) if r.as_bytes().get(1) == Some(&b':') => PathBuf::from(r),
        _ => p.to_path_buf(),
    }
}

fn now_rfc3339() -> String {
    humantime::format_rfc3339_seconds(SystemTime::now()).to_string()
}

fn method_name(m: &UninstallMethod) -> &'static str {
    match m {
        UninstallMethod::Command(_) => "command",
        UninstallMethod::SteamUri(_) => "steam",
        UninstallMethod::WindowsApps => "windows_apps",
    }
}

fn method_label(m: &UninstallMethod) -> String {
    match m {
        UninstallMethod::Command(c) => {
            let folder = c.exe.parent().and_then(|p| p.file_name()).map(|n| n.to_string_lossy().into_owned());
            format!("{}의 제거 프로그램", folder.unwrap_or_else(|| c.exe.display().to_string()))
        }
        UninstallMethod::SteamUri(_) => "Steam".into(),
        UninstallMethod::WindowsApps => "Windows 설정".into(),
    }
}

/// What is actually launched (never the stripped flags).
fn command_line(m: &UninstallMethod) -> String {
    match m {
        UninstallMethod::Command(c) => format!("\"{}\" {}", c.exe.display(), c.args).trim_end().to_string(),
        UninstallMethod::SteamUri(id) => format!("steam://uninstall/{id}"),
        UninstallMethod::WindowsApps => "ms-settings:appsfeatures".into(),
    }
}

fn gone_name(g: Gone) -> &'static str {
    match g {
        Gone::Yes => "gone",
        Gone::No => "left",
        Gone::Unknown => "unknown",
    }
}

fn outcome_name(o: &RunOutcome, gone: Gone) -> &'static str {
    match o {
        RunOutcome::UacCancelled => "uac_cancelled",
        RunOutcome::Launched => "launched",
        RunOutcome::Exited(_) => gone_name(gone),
    }
}

const SOURCES_CHANGED: &str = "목록이 바뀌었습니다. 다시 열어 주세요";

/// What the user saw for one row: path, kind and (for a group) its exact member names, never sizes.
fn cand_sig(c: &backup::BackupCandidate) -> String {
    let path = c.path.display().to_string().to_lowercase();
    match &c.kind {
        backup::CandKind::Dir => format!("dir|{path}"),
        backup::CandKind::File => format!("file|{path}"),
        backup::CandKind::Group(m) => {
            let mut names: Vec<String> = m.iter().map(|p| p.display().to_string().to_lowercase()).collect();
            names.sort();
            format!("group|{path}|{}|{}", names.len(), names.join(";"))
        }
    }
}

/// Ids only mean something against the list the user saw: every row's signature, in id order, must be the same now.
fn sources_match(shown: &[String], p: &backup::BackupPreview) -> bool {
    shown.len() == p.candidates.len() && shown.iter().zip(&p.candidates).all(|(s, c)| s.to_lowercase() == cand_sig(c))
}

fn install_bytes(scan_owner: &Owner) -> Option<u64> {
    scan_owner.locations.iter().find(|l| l.in_install_dir).map(|l| l.bytes)
}

#[derive(Serialize)]
pub struct CandView {
    id: u32,
    sig: String,
    path: String,
    kind: &'static str,
    count: Option<usize>,
    bytes: u64,
    checked: bool,
    reason: Option<&'static str>,
}

#[derive(Serialize)]
pub struct ExcludedView {
    name: String,
    bytes: u64,
}

#[derive(Serialize)]
pub struct BackupView {
    dest: String,
    home: Option<String>,
    candidates: Vec<CandView>,
    excluded: Vec<ExcludedView>,
}

/// A view whenever there is something to show: rows, or only what was left out (the user must see reductions).
fn backup_view(b: &backup::BackupPreview) -> Option<BackupView> {
    (!b.candidates.is_empty() || !b.excluded.is_empty()).then(|| BackupView {
        dest: b.dest.display().to_string(),
        home: std::env::var("USERPROFILE").ok(),
        candidates: b.candidates.iter().map(cand_view).collect(),
        excluded: b.excluded.iter().map(|(name, bytes)| ExcludedView { name: name.clone(), bytes: *bytes }).collect(),
    })
}

fn cand_view(c: &backup::BackupCandidate) -> CandView {
    let (kind, count) = match &c.kind {
        backup::CandKind::Dir => ("dir", None),
        backup::CandKind::File => ("file", None),
        backup::CandKind::Group(m) => ("group", Some(m.len())),
    };
    CandView { id: c.id, sig: cand_sig(c), path: c.path.display().to_string(), kind, count, bytes: c.bytes, checked: c.checked, reason: c.reason }
}

/// `method` is "none" (with `blocked` set) when the owner has no uninstall method; the UI must handle that.
#[derive(Serialize)]
pub struct UninstallPreview {
    id: u32,
    name: String,
    bytes: u64,
    method: &'static str,
    method_label: String,
    backup: Option<BackupView>,
    download_bytes: Option<u64>,
    elevated: bool,
    blocked: Option<String>,
}

fn build_preview(scan: &Scan, attr: &Attribution, owner: &Owner, root: Option<&Path>, elevated: bool, busy: Option<&str>) -> UninstallPreview {
    let mut p = UninstallPreview { id: owner.id, name: owner.name.clone(), bytes: owner.bytes, method: "none", method_label: String::new(), backup: None, download_bytes: None, elevated, blocked: busy.map(String::from) };
    let method = match uninstall::method_for(owner) {
        Ok(m) => m,
        Err(e) => {
            p.blocked.get_or_insert(e.into());
            return p;
        }
    };
    p.method = method_name(&method);
    p.method_label = method_label(&method);
    if owner.app_source == Some(SRC_RIOT) || !matches!(method, UninstallMethod::Command(_)) {
        p.download_bytes = install_bytes(owner);
    }
    match root {
        Some(r) => {
            let b = backup::preview(scan, attr, owner, r, SystemTime::now());
            p.backup = backup_view(&b);
        }
        None => {
            p.blocked.get_or_insert(NO_DOCS.into());
        }
    }
    p
}

/// Owner ids are list positions that change on every rescan, so an id is only trusted together with its key.
fn owner_checked<'a>(a: &'a Attribution, id: u32, key: &str) -> Result<&'a Owner, &'static str> {
    let o = a.owners.get(id as usize).filter(|o| o.id == id).ok_or("잘못된 소유자 ID입니다")?;
    if o.key == key { Ok(o) } else { Err("스캔 결과가 바뀌었습니다. 다시 시도해 주세요") }
}

#[tauri::command]
pub fn uninstall_preview(key: String, state: State<'_, AppState>) -> Result<UninstallPreview, String> {
    let guard = state.scan.lock().unwrap();
    let (s, a) = guard.as_ref().ok_or(NO_SCAN)?;
    let owner = a.owners.iter().find(|o| o.key == key).ok_or("잘못된 소유자입니다")?;
    Ok(build_preview(s, a, owner, backups_root().as_deref(), elevation::is_elevated(), state.busy_reason()))
}

#[derive(Serialize)]
pub struct FailedView {
    path: String,
    reason: String,
}

#[derive(Serialize)]
pub struct UninstallResult {
    /// "gone"|"left"|"unknown"|"launched"|"uac_cancelled"|"backup_failed"|"launch_failed"
    outcome: &'static str,
    launch_error: Option<String>,
    freed_estimate: u64,
    leftover_bytes: u64,
    backup_path: Option<String>,
    backup_failed: Vec<FailedView>,
    stripped: Vec<String>,
}

#[tauri::command]
pub async fn run_uninstall(id: u32, key: String, sources: Vec<String>, selected: Vec<u32>, app: AppHandle, state: State<'_, AppState>) -> Result<UninstallResult, String> {
    // ponytail: the op guard lives in this async fn and relies on Tauri running the command future to completion
    let _op = state.begin_op("uninstall")?;
    let root = backups_root().ok_or(NO_DOCS)?;
    let (owner, method, dir, preview, freed, leftover) = {
        let guard = state.scan.lock().unwrap();
        let (s, a) = guard.as_ref().ok_or(NO_SCAN)?;
        let owner = owner_checked(a, id, &key)?.clone();
        let method = uninstall::method_for(&owner)?;
        let dir = backup::install_dir(s, &owner);
        let preview = backup::preview(s, a, &owner, &root, SystemTime::now());
        let freed = install_bytes(&owner).unwrap_or(0);
        let leftover = owner.bytes.saturating_sub(freed);
        (owner, method, dir, preview, freed, leftover)
    };
    if !sources_match(&sources, &preview) {
        return Err(SOURCES_CHANGED.into());
    }
    *state.last_uninstall.lock().unwrap() = Some(crate::state::LastUninstall { key: owner.key.clone(), install_dir: dir.clone(), uninstall_key: owner.uninstall_key.clone() });
    state.stop_waiting.store(false, Ordering::Relaxed);
    let stop = state.stop_waiting.clone();
    let (o2, m2, d2, p2) = (owner.clone(), method.clone(), dir.clone(), preview.clone());
    if !selected.is_empty() {
        let _ = app.emit("uninstall-phase", "backup");
    }
    let flow = tauri::async_runtime::spawn_blocking(move || {
        backup::backup_then_uninstall(&p2, &selected, &o2, d2.as_deref(), &m2, env!("CARGO_PKG_VERSION"), &stop, &|| {
            let _ = app.emit("uninstall-phase", "uninstall");
        })
    })
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())?;
    let stripped = match &method {
        UninstallMethod::Command(c) => c.stripped.clone(),
        _ => vec![],
    };
    let mut res = UninstallResult { outcome: "backup_failed", launch_error: None, freed_estimate: freed, leftover_bytes: leftover, backup_path: None, backup_failed: vec![], stripped: stripped.clone() };
    let mut exit_code = None;
    let mut install_gone = None;
    match flow {
        Flow::BackupFailed(e) => {
            res.freed_estimate = 0;
            res.leftover_bytes = 0;
            res.backup_failed = match e {
                BackupError::Copy { failed } => failed.into_iter().map(|(p, r)| FailedView { path: p.display().to_string(), reason: r }).collect(),
                BackupError::Verify => vec![FailedView { path: preview.dest.display().to_string(), reason: "백업을 확인하지 못했습니다".into() }],
                BackupError::Io(m) => vec![FailedView { path: preview.dest.display().to_string(), reason: m }],
            };
        }
        Flow::LaunchFailed { manifest, error } => {
            res.outcome = "launch_failed";
            res.backup_path = manifest.map(|_| preview.dest.display().to_string());
            res.freed_estimate = 0;
            res.leftover_bytes = 0;
            res.launch_error = Some(error);
        }
        Flow::Ran { manifest, outcome } => {
            res.backup_path = manifest.map(|_| preview.dest.display().to_string());
            if let RunOutcome::Exited(c) = outcome {
                exit_code = Some(c);
            }
            let gone = if matches!(outcome, RunOutcome::Exited(_)) { uninstall::is_gone(dir.as_deref(), owner.uninstall_key.as_deref()) } else { Gone::Unknown };
            res.outcome = outcome_name(&outcome, gone);
            if res.outcome == "uac_cancelled" {
                res.freed_estimate = 0;
                res.leftover_bytes = 0;
            }
            if matches!(outcome, RunOutcome::Exited(_)) {
                install_gone = dir.as_deref().and_then(|d| match uninstall::is_gone(Some(d), None) { Gone::Yes => Some(true), Gone::No => Some(false), Gone::Unknown => None });
            }
        }
    }
    if let Some(p) = settings::actions_log_path() {
        // a log failure never turns a finished uninstall into an error
        let _ = actions_log::append(
            &p,
            &UninstallLog {
                at: now_rfc3339(),
                kind: "uninstall",
                app_version: env!("CARGO_PKG_VERSION").into(),
                key: owner.key.clone(),
                name: owner.name.clone(),
                backup_path: res.backup_path.clone(),
                command: command_line(&method),
                stripped,
                exit_code,
                install_dir_gone: install_gone,
                outcome: res.outcome.into(),
                error: res.launch_error.clone(),
            },
        );
    }
    Ok(res)
}

#[tauri::command]
pub fn stop_waiting(state: State<'_, AppState>) {
    state.stop_waiting.store(true, Ordering::Relaxed);
}

#[tauri::command]
pub fn recheck_uninstall(key: String, state: State<'_, AppState>) -> Result<&'static str, String> {
    let g = state.last_uninstall.lock().unwrap();
    let l = g.as_ref().filter(|l| l.key == key).ok_or("확인할 제거 기록이 없습니다")?;
    Ok(gone_name(uninstall::is_gone(l.install_dir.as_deref(), l.uninstall_key.as_deref())))
}

#[derive(Serialize)]
pub struct BackupRow {
    path: String,
    ok: bool,
    name: String,
    created_at: String,
    bytes: u64,
}

fn backup_rows(list: Vec<Listed>) -> Vec<BackupRow> {
    list.into_iter()
        .map(|l| match l {
            Listed::Ok { path, manifest, bytes } => BackupRow { path: path.display().to_string(), ok: true, name: manifest.owner_name, created_at: manifest.created_at, bytes },
            Listed::Broken { path } => {
                let name = path.parent().and_then(|p| p.file_name()).map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                BackupRow { path: path.display().to_string(), ok: false, name, created_at: path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(), bytes: 0 }
            }
        })
        .collect()
}

#[tauri::command]
pub fn list_backups() -> Vec<BackupRow> {
    backups_root().map(|r| backup_rows(backup::list(&r))).unwrap_or_default()
}

/// The listed, readable backup at `path` (which must be inside `root`); anything else is an error.
fn resolve_backup(root: &Path, path: &Path) -> Result<(PathBuf, Manifest), String> {
    let p = contained(root, path).ok_or("백업 폴더 안의 경로가 아닙니다")?;
    backup::list(root)
        .into_iter()
        .find_map(|l| match l {
            Listed::Ok { path, manifest, .. } if path.canonicalize().ok().as_deref() == Some(p.as_path()) => Some((path, manifest)),
            _ => None,
        })
        .ok_or_else(|| "읽을 수 없는 백업입니다".into())
}

#[derive(Serialize)]
pub struct TargetView {
    from: String,
    to: String,
}

#[derive(Serialize)]
pub struct RestorePreview {
    name: String,
    created_at: String,
    targets: Vec<TargetView>,
    unwritable: Vec<String>,
    overwrite_files: u64,
    elevated: bool,
    blocked: Option<String>,
}

#[tauri::command]
pub fn restore_preview(path: String, state: State<'_, AppState>) -> Result<RestorePreview, String> {
    let root = backups_root().ok_or(NO_DOCS)?;
    let (dir, m) = resolve_backup(&root, Path::new(&path))?;
    let elevated = elevation::is_elevated();
    let guard = state.scan.lock().unwrap();
    let (s, a) = guard.as_ref().ok_or(NO_SCAN)?;
    let plan = backup::restore_plan(&m, &dir, s, a, elevated);
    Ok(RestorePreview {
        name: m.owner_name,
        created_at: m.created_at,
        targets: plan.targets.iter().map(|(f, t)| TargetView { from: f.display().to_string(), to: t.display().to_string() }).collect(),
        unwritable: plan.unwritable.iter().map(|p| p.display().to_string()).collect(),
        overwrite_files: plan.overwrite_files,
        elevated,
        blocked: state.busy_reason().or(plan.blocked).map(String::from),
    })
}

/// Err is only for blocked/invalid requests; copy failures come back in `failures` next to the real `files` count.
#[derive(Serialize)]
pub struct RestoreResult {
    files: u64,
    failures: Vec<FailedView>,
}

#[tauri::command]
pub async fn run_restore(path: String, state: State<'_, AppState>) -> Result<RestoreResult, String> {
    // ponytail: the op guard lives in this async fn and relies on Tauri running the command future to completion
    let _op = state.begin_op("restore")?;
    let root = backups_root().ok_or(NO_DOCS)?;
    let (dir, m) = resolve_backup(&root, Path::new(&path))?;
    let plan = {
        let guard = state.scan.lock().unwrap();
        let (s, a) = guard.as_ref().ok_or(NO_SCAN)?;
        backup::restore_plan(&m, &dir, s, a, elevation::is_elevated())
    };
    if let Some(b) = plan.blocked {
        return Err(b.into());
    }
    let p2 = plan.clone();
    let res = tauri::async_runtime::spawn_blocking(move || backup::restore(&p2)).await.map_err(|e| e.to_string())?;
    let (files, failures): (u64, Vec<(PathBuf, String)>) = match res {
        Ok(n) => (n, vec![]),
        Err(e) => e,
    };
    let mut failures = failures;
    failures.extend(plan.unwritable.iter().map(|p| (p.clone(), "쓸 수 없는 위치 (관리자 권한 필요)".to_string())));
    if let Some(p) = settings::actions_log_path() {
        let _ = actions_log::append(
            &p,
            &RestoreLog {
                at: now_rfc3339(),
                kind: "restore",
                app_version: env!("CARGO_PKG_VERSION").into(),
                backup_path: dir.display().to_string(),
                targets: plan.targets.iter().map(|t| t.1.display().to_string()).collect(),
                files,
                failures: failures.iter().take(20).map(|(p, r)| format!("{}: {r}", p.display())).collect(),
                failures_total: failures.len(),
            },
        );
    }
    Ok(RestoreResult { files, failures: failures.into_iter().map(|(p, reason)| FailedView { path: p.display().to_string(), reason }).collect() })
}

#[tauri::command]
pub fn open_backup_folder(path: String) -> Result<(), String> {
    let root = backups_root().ok_or(NO_DOCS)?;
    open_in_explorer(&root, Path::new(&path))
}

fn open_in_explorer(root: &Path, path: &Path) -> Result<(), String> {
    let p = contained(root, path).ok_or("백업 폴더 안의 경로가 아닙니다")?;
    std::process::Command::new("explorer").arg(display_path(&p)).spawn().map(|_| ()).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn owner(id: u32, key: &str) -> Owner {
        use disk_god_core::attribution::OwnerKind;
        Owner { id, kind: OwnerKind::Game, name: "n".into(), evidence: String::new(), bytes: 5, removable: 0, user_data: 0, last_played: None, app_source: None, steam_appid: None, playtime_min: None, uninstall: None, uninstall_key: None, locations: vec![], shared_name: false, key: key.into(), dev_project: None, dev_tool: None }
    }

    #[test]
    fn owner_id_must_match_key() {
        let a = Attribution { owners: vec![owner(0, "app:a"), owner(1, "app:b")], unclassified: 0, unlinked: 0, unclassified_items: vec![] };
        assert_eq!(owner_checked(&a, 1, "app:b").unwrap().key, "app:b");
        assert!(owner_checked(&a, 1, "app:a").is_err(), "rescan shifted the ids");
        assert!(owner_checked(&a, 9, "app:a").is_err());
    }

    #[test]
    fn display_path_strips_verbatim_prefix() {
        assert_eq!(display_path(Path::new(r"\\?\C:\Users\a")), PathBuf::from(r"C:\Users\a"));
        assert_eq!(display_path(Path::new(r"\\?\UNC\srv\share\a")), PathBuf::from(r"\\srv\share\a"));
        assert_eq!(display_path(Path::new(r"C:\x")), PathBuf::from(r"C:\x"));
        assert_eq!(display_path(Path::new(r"\\?\Volume{1}\x")), PathBuf::from(r"\\?\Volume{1}\x"));
    }

    #[test]
    fn busy_reason_lands_in_preview() {
        let d = tempfile::tempdir().unwrap();
        let sc = disk_god_core::scan::scan(d.path(), &|_| {}).unwrap();
        let a = Attribution { owners: vec![], unclassified: 0, unlinked: 0, unclassified_items: vec![] };
        let o = owner(0, "app:a"); // not eligible / no method: method "none"
        let p = build_preview(&sc, &a, &o, Some(d.path()), false, Some("다른 작업이 진행 중입니다"));
        assert_eq!(p.blocked.as_deref(), Some("다른 작업이 진행 중입니다"));
        assert_eq!(p.method, "none");
        assert!(p.download_bytes.is_none());
    }

    #[test]
    fn preview_blocks_while_busy() {
        let s = AppState::default();
        assert!(s.busy_reason().is_none());
        let g = s.begin_op("uninstall").unwrap();
        assert_eq!(s.busy_reason(), Some("다른 작업이 진행 중입니다"));
        drop(g);
        let _scan = s.try_begin().unwrap();
        assert!(s.busy_reason().is_some());
    }

    #[test]
    fn open_folder_rejects_outside_backups_root() {
        let d = tempfile::tempdir().unwrap();
        let root = d.path().join("backups");
        let inside = root.join("App").join("2026-01-01_0000");
        let sibling = d.path().join("backups2");
        let outside = d.path().join("elsewhere");
        for p in [&inside, &sibling, &outside] {
            std::fs::create_dir_all(p).unwrap();
        }
        assert!(contained(&root, &inside).is_some());
        assert!(contained(&root, &root).is_some());
        assert!(contained(&root, &sibling).is_none(), "prefix of the name is not containment");
        assert!(contained(&root, &outside).is_none());
        assert!(contained(&root, &inside.join("..").join("..").join("..").join("elsewhere")).is_none(), ".. is resolved");
        assert!(contained(&root, &root.join("missing")).is_none());
        // the public path refuses before anything could be spawned
        assert!(open_in_explorer(&root, &outside).is_err());
    }

    #[test]
    fn shown_sources_must_match_recomputed() {
        let c = |id, path: &str, bytes| backup::BackupCandidate { id, path: PathBuf::from(path), kind: backup::CandKind::Dir, bytes, checked: true, reason: None };
        let p = backup::BackupPreview { candidates: vec![c(0, r"C:\A\Saved", 1), c(1, r"C:\B", 2)], excluded: vec![], dest: PathBuf::new() };
        let sig = |i: usize| cand_sig(&p.candidates[i]);
        assert!(sources_match(&[sig(0).to_uppercase(), sig(1)], &p));
        assert!(!sources_match(&[r"C:\A\Saved".into(), r"C:\B".into()], &p), "bare paths are not signatures");
        assert!(!sources_match(&[sig(1), sig(0)], &p), "ids are positions: a reorder would copy another folder");
        assert!(!sources_match(&[sig(0)], &p), "a root vanished");
        assert!(!sources_match(&[], &p), "dialog promised no backup");
        let none = backup::BackupPreview { candidates: vec![], excluded: vec![], dest: PathBuf::new() };
        assert!(sources_match(&[], &none));
        assert!(!sources_match(&[r"C:\A".into()], &none));
    }

    #[test]
    fn changed_group_members_are_rejected() {
        let g = |members: &[&str]| backup::BackupPreview {
            candidates: vec![backup::BackupCandidate { id: 0, path: PathBuf::from(r"C:\A"), kind: backup::CandKind::Group(members.iter().map(|m| PathBuf::from(format!(r"C:\A\{m}"))).collect()), bytes: 1, checked: true, reason: None }],
            excluded: vec![],
            dest: PathBuf::new(),
        };
        let shown = vec![cand_sig(&g(&["a", "b"]).candidates[0])];
        assert!(sources_match(&shown, &g(&["b", "a"])));
        assert!(!sources_match(&shown, &g(&["a", "b", "c"])), "a new small child appeared");
        assert!(!sources_match(&shown, &g(&["a"])), "a child vanished");
        assert!(!sources_match(&shown, &g(&["a", "c"])), "same count, different member");
    }

    #[test]
    fn excluded_only_still_gets_a_backup_view() {
        let b = backup::BackupPreview { candidates: vec![], excluded: vec![("cache".into(), 5)], dest: PathBuf::from("d") };
        let v = backup_view(&b).expect("excluded items must stay visible");
        assert!(v.candidates.is_empty() && v.excluded.len() == 1 && v.excluded[0].bytes == 5);
        assert!(backup_view(&backup::BackupPreview { candidates: vec![], excluded: vec![], dest: PathBuf::new() }).is_none());
    }

    #[test]
    fn outcome_and_label_mapping() {
        assert_eq!(outcome_name(&RunOutcome::Exited(0), Gone::Yes), "gone");
        assert_eq!(outcome_name(&RunOutcome::Exited(0), Gone::No), "left");
        assert_eq!(outcome_name(&RunOutcome::Exited(3), Gone::Unknown), "unknown");
        assert_eq!(outcome_name(&RunOutcome::Launched, Gone::Yes), "launched");
        assert_eq!(outcome_name(&RunOutcome::UacCancelled, Gone::No), "uac_cancelled");
        let c = uninstall::UninstallCommand { exe: PathBuf::from(r"C:\Riot Games\Riot Client\uninst.exe"), args: "--x".into(), stripped: vec!["/S".into()] };
        let m = UninstallMethod::Command(c);
        assert_eq!(method_label(&m), "Riot Client의 제거 프로그램");
        assert_eq!(command_line(&m), r#""C:\Riot Games\Riot Client\uninst.exe" --x"#);
        assert_eq!(command_line(&UninstallMethod::SteamUri(7)), "steam://uninstall/7");
    }
}
