//! 제거 전 사용자 설정 백업, 목록, 복원. 백업이 검증되지 않으면 제거 프로그램은 절대 실행하지 않는다.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use windows_sys::Win32::Foundation::{FILETIME, SYSTEMTIME};
use windows_sys::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime};

use crate::attribution::rules::backup_cfg;
use crate::attribution::{Attribution, Owner};
use crate::cleanup::{link_or_cloud, real_link};
use crate::scan::Scan;
use crate::uninstall::{run, RunOutcome, UninstallMethod};

const EXCLUDED_DIRS: [&str; 5] = ["logs", "log", "crashdumps", "crashes", "cache"];
const EXCLUDED_EXT: [&str; 2] = ["log", "dmp"];
const REASON_BROWSER: &str = "앱 안 브라우저 데이터 — 보통 로그인하면 다시 받음";
const REASON_BIG: &str = "큰 폴더 — 필요하면 체크";
const SOURCES_CHANGED: &str = "목록이 바뀌었습니다. 다시 열어 주세요";
const BLOCKED_ELEVATED: &str = "관리자 모드에서는 복원할 수 없습니다 (파일 소유자가 바뀝니다)";
const BLOCKED_MISSING: &str = "먼저 다시 설치하고 다시 스캔하세요";
const BLOCKED_UNWRITABLE: &str = "쓸 수 있는 복원 위치가 없습니다 (관리자 권한 필요)";
const BLOCKED_NO_BACKUP: &str = "백업 폴더가 없어 복원할 수 없습니다";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum EntryKind {
    /// Also what version 1 manifests (no `kind`) mean.
    #[default]
    Dir,
    File,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BackupEntry {
    pub dir: String,
    /// A folder (`Dir`) or, for `File`, the file itself; its copy is `dir/<file name>`.
    pub original: PathBuf,
    #[serde(default)]
    pub kind: EntryKind,
    pub files: u64,
    pub bytes: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Manifest {
    pub version: u32,
    pub owner_name: String,
    pub owner_key: String,
    pub install_dir: Option<PathBuf>,
    pub created_at: String,
    pub app_version: String,
    pub entries: Vec<BackupEntry>,
}

#[derive(Serialize, Deserialize)]
struct DiskOwner {
    name: String,
    key: String,
}

#[derive(Serialize, Deserialize)]
struct Disk {
    version: u32,
    owner: DiskOwner,
    install_dir: Option<PathBuf>,
    created_at: String,
    app_version: String,
    entries: Vec<BackupEntry>,
}

impl From<&Manifest> for Disk {
    fn from(m: &Manifest) -> Disk {
        Disk {
            version: m.version,
            owner: DiskOwner { name: m.owner_name.clone(), key: m.owner_key.clone() },
            install_dir: m.install_dir.clone(),
            created_at: m.created_at.clone(),
            app_version: m.app_version.clone(),
            entries: m.entries.clone(),
        }
    }
}

impl From<Disk> for Manifest {
    fn from(d: Disk) -> Manifest {
        Manifest {
            version: d.version,
            owner_name: d.owner.name,
            owner_key: d.owner.key,
            install_dir: d.install_dir,
            created_at: d.created_at,
            app_version: d.app_version,
            entries: d.entries,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CandKind {
    Dir,
    File,
    /// Many small items of one folder shown as one row (`path` of the candidate is that folder).
    Group(Vec<PathBuf>),
}

/// One row the user can check: a direct child of a backup root. `bytes` is what copying it would write.
#[derive(Clone, Debug)]
pub struct BackupCandidate {
    pub id: u32,
    pub path: PathBuf,
    pub kind: CandKind,
    pub bytes: u64,
    pub checked: bool,
    pub reason: Option<&'static str>,
}

#[derive(Clone, Debug)]
pub struct BackupPreview {
    pub candidates: Vec<BackupCandidate>,
    /// Cache/log/crash items left out (name, bytes), summed by name, at any depth.
    pub excluded: Vec<(String, u64)>,
    pub dest: PathBuf,
}

impl BackupPreview {
    pub fn checked(&self) -> impl Iterator<Item = &BackupCandidate> {
        self.candidates.iter().filter(|c| c.checked)
    }
}

#[derive(Debug)]
pub enum BackupError {
    Copy { failed: Vec<(PathBuf, String)> },
    Verify,
    Io(String),
}

#[derive(Debug)]
pub enum Flow {
    BackupFailed(BackupError),
    Ran { manifest: Option<Manifest>, outcome: RunOutcome },
    /// The backup is done but the uninstaller could not be started (error text).
    LaunchFailed { manifest: Option<Manifest>, error: String },
}

#[derive(Debug)]
pub enum Listed {
    Ok { path: PathBuf, manifest: Manifest, bytes: u64 },
    Broken { path: PathBuf },
}

#[derive(Clone, Debug)]
pub struct RestorePlan {
    /// (backup folder, folder to copy it into)
    pub targets: Vec<(PathBuf, PathBuf)>,
    pub overwrite_files: u64,
    /// Files the manifest says the backup holds; a restore that copies fewer is a failure.
    pub expected_files: u64,
    pub blocked: Option<&'static str>,
    /// Restore targets the current rights cannot write to; left out of `targets` and every count.
    pub unwritable: Vec<PathBuf>,
}

/// R1: the first location that is the owner's install folder.
pub fn install_dir(scan: &Scan, owner: &Owner) -> Option<PathBuf> {
    owner.locations.iter().find(|l| l.in_install_dir).map(|l| scan.path_of(l.node))
}

/// Local `YYYY-MM-DD HH:MM`.
fn local_stamp(t: SystemTime) -> String {
    let secs = t.duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    let ticks = (secs + 11_644_473_600) * 10_000_000;
    let ft = FILETIME { dwLowDateTime: ticks as u32, dwHighDateTime: (ticks >> 32) as u32 };
    let (mut utc, mut loc): (SYSTEMTIME, SYSTEMTIME) = unsafe { (std::mem::zeroed(), std::mem::zeroed()) };
    unsafe {
        if FileTimeToSystemTime(&ft, &mut utc) == 0 || SystemTimeToTzSpecificLocalTime(std::ptr::null(), &utc, &mut loc) == 0 {
            loc = utc;
        }
    }
    format!("{:04}-{:02}-{:02} {:02}:{:02}", loc.wYear, loc.wMonth, loc.wDay, loc.wHour, loc.wMinute)
}

fn sanitize(name: &str) -> String {
    let s: String = name.chars().map(|c| if "<>:\"/\\|?*".contains(c) || c.is_control() { '_' } else { c }).collect();
    let s = s.trim_end_matches(['.', ' ']).trim_start();
    let stem = s.split('.').next().unwrap_or("").trim_end().to_uppercase();
    let b = stem.as_bytes();
    let reserved = matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || ((stem.starts_with("COM") || stem.starts_with("LPT")) && b.len() == 4 && b[3].is_ascii_digit() && b[3] != b'0');
    if s.is_empty() {
        "_".into()
    } else if reserved {
        format!("{s}_")
    } else {
        s.into()
    }
}

/// Is `p` somewhere under `...\AppData\Roaming` (any user, any case)?
fn in_roaming(p: &Path) -> bool {
    let c: Vec<String> = p.components().map(|c| c.as_os_str().to_string_lossy().to_lowercase()).collect();
    c.windows(2).any(|w| w[0] == "appdata" && w[1] == "roaming")
}

/// Folders worth backing up for this location: a Roaming location whole; inside an install folder only user-data
/// roots at most 2 levels below it (deeper is resources); elsewhere the user-data roots.
fn backup_roots(scan: &Scan, owner: &Owner, l: &crate::attribution::Location) -> Vec<PathBuf> {
    let loc = scan.path_of(l.node);
    if l.in_install_dir {
        let shallow = |p: &PathBuf| p.strip_prefix(&loc).is_ok_and(|r| r.components().count() <= 2);
        l.user_data_roots.iter().map(|&n| scan.path_of(n)).filter(shallow).collect()
    } else if l.backup_whole || in_roaming(&loc) {
        // A per-user app can live inside this Roaming folder (…\Xin): then "whole" would include its binaries.
        let installs: Vec<PathBuf> = owner.locations.iter().filter(|x| x.in_install_dir).map(|x| scan.path_of(x.node)).filter(|i| i.starts_with(&loc)).collect();
        if installs.is_empty() {
            vec![loc]
        } else {
            l.user_data_roots.iter().map(|&n| scan.path_of(n)).filter(|p| !installs.iter().any(|i| p.starts_with(i))).collect()
        }
    } else {
        l.user_data_roots.iter().map(|&n| scan.path_of(n)).collect()
    }
}

fn is_browser(name: &str) -> bool {
    let n = name.to_lowercase();
    backup_cfg().browser_dirs.contains(&n)
}

/// Links and offline placeholders, plus browser-data folders: what copying a normal (non-browser) candidate leaves out.
fn skip_browser(p: &Path, md: &fs::Metadata) -> bool {
    link_or_cloud(p, md) || (md.is_dir() && is_browser(&p.file_name().unwrap_or_default().to_string_lossy()))
}

/// Everything under `p` (links and placeholders not followed), for the "left out" sizes.
fn tree_bytes(p: &Path) -> u64 {
    let Ok(md) = fs::symlink_metadata(p) else { return 0 };
    if link_or_cloud(p, &md) {
        0
    } else if md.is_dir() {
        fs::read_dir(p).into_iter().flatten().flatten().map(|e| tree_bytes(&e.path())).sum()
    } else {
        md.len()
    }
}

fn note(ex: &mut Vec<(String, u64)>, name: &str, bytes: u64) {
    match ex.iter_mut().find(|e| e.0.to_lowercase() == name.to_lowercase()) {
        Some(e) => e.1 += bytes,
        None => ex.push((name.into(), bytes)),
    }
}

/// Excluded items below `dir`: cache/log/crash names, and (when `browser`) browser-data folders; the same ones `gather` skips.
// ponytail: a second walk of the tree, only for the summary; sizes in candidates come from `gather` itself.
fn note_deep(dir: &Path, browser: bool, ex: &mut Vec<(String, u64)>) {
    for e in fs::read_dir(dir).into_iter().flatten().flatten() {
        let Ok(md) = fs::symlink_metadata(e.path()) else { continue };
        if link_or_cloud(&e.path(), &md) {
            continue;
        }
        let name = e.file_name().to_string_lossy().into_owned();
        if excluded(&name, md.is_dir()) || (browser && md.is_dir() && is_browser(&name)) {
            note(ex, &name, tree_bytes(&e.path()));
        } else if md.is_dir() {
            note_deep(&e.path(), browser, ex);
        }
    }
}

/// The files a candidate copies: (folder they are relative to, files). A browser-data candidate keeps the browser
/// names inside it (only cache/log/crash are dropped); any other candidate drops them too.
fn gather(c: &BackupCandidate, errs: &mut Vec<(PathBuf, String)>) -> (PathBuf, Vec<(PathBuf, u64)>) {
    if let CandKind::Group(members) = &c.kind {
        let mut v = Vec::new();
        for m in members {
            let (_, files) = collect(m, skip_browser, errs);
            let name = m.file_name().unwrap_or_default();
            let dir = fs::symlink_metadata(m).is_ok_and(|md| md.is_dir());
            v.extend(files.into_iter().map(|(rel, n)| (if dir { Path::new(name).join(rel) } else { rel }, n)));
        }
        return (c.path.clone(), v);
    }
    let name = c.path.file_name().unwrap_or_default().to_string_lossy();
    collect(&c.path, if is_browser(&name) { link_or_cloud } else { skip_browser }, errs)
}

/// The rows for one backup root: its direct children (a file root is its own row).
fn root_candidates(root: &Path, md: &fs::Metadata, ex: &mut Vec<(String, u64)>) -> Vec<BackupCandidate> {
    let cfg = backup_cfg();
    let whole = || vec![BackupCandidate { id: 0, path: root.to_path_buf(), kind: CandKind::Dir, bytes: 0, checked: true, reason: None }];
    let mut kids: Vec<PathBuf> = if md.is_dir() {
        match fs::read_dir(root).and_then(|rd| rd.map(|e| e.map(|e| e.path())).collect()) {
            Ok(k) => k,
            // Unreadable: keep the root as one row so the backup fails loudly instead of silently skipping it.
            Err(_) => return whole(),
        }
    } else {
        vec![root.to_path_buf()]
    };
    kids.sort_by_key(|k| k.file_name().unwrap_or_default().to_string_lossy().to_lowercase());
    let mut rows = Vec::new();
    for kid in kids {
        let md = fs::symlink_metadata(&kid);
        if md.as_ref().is_ok_and(|m| link_or_cloud(&kid, m)) {
            continue;
        }
        let is_dir = md.as_ref().is_ok_and(|m| m.is_dir());
        let name = kid.file_name().unwrap_or_default().to_string_lossy().into_owned();
        if excluded(&name, is_dir) {
            note(ex, &name, tree_bytes(&kid));
            continue;
        }
        let browser = is_browser(&name);
        if is_dir {
            note_deep(&kid, !browser, ex);
        }
        let mut c = BackupCandidate { id: 0, path: kid, kind: if is_dir { CandKind::Dir } else { CandKind::File }, bytes: 0, checked: true, reason: None };
        let mut errs = Vec::new();
        let (_, files) = gather(&c, &mut errs);
        if files.is_empty() && errs.is_empty() {
            continue; // nothing would be copied: not promised
        }
        c.bytes = files.iter().map(|f| f.1).sum();
        if browser && is_dir {
            (c.checked, c.reason) = (false, Some(REASON_BROWSER));
        } else if c.bytes > cfg.big_bytes {
            (c.checked, c.reason) = (false, Some(REASON_BIG));
        }
        rows.push(c);
    }
    if rows.len() > cfg.group_over {
        let (small, mut rest): (Vec<_>, Vec<_>) = rows.into_iter().partition(|c| c.checked);
        if !small.is_empty() {
            rest.push(BackupCandidate {
                id: 0,
                path: root.to_path_buf(),
                bytes: small.iter().map(|c| c.bytes).sum(),
                kind: CandKind::Group(small.into_iter().map(|c| c.path).collect()),
                checked: true,
                reason: None,
            });
        }
        rows = rest;
    }
    rows
}

pub fn preview(scan: &Scan, _attr: &Attribution, owner: &Owner, backups_root: &Path, now: SystemTime) -> BackupPreview {
    let (mut candidates, mut excluded) = (Vec::new(), Vec::new());
    let mut roots: Vec<(PathBuf, fs::Metadata)> = Vec::new();
    for l in &owner.locations {
        for path in backup_roots(scan, owner, l) {
            // A root that is a link or an offline placeholder cannot be backed up: drop it so the caller sees "no backup".
            if let Ok(md) = fs::symlink_metadata(&path) {
                if !link_or_cloud(&path, &md) {
                    roots.push((path, md));
                }
            }
        }
    }
    // A root under another root is already covered by the outer one's rows: one row per path, bytes counted once.
    let all: Vec<PathBuf> = roots.iter().map(|r| r.0.clone()).collect();
    let mut seen: Vec<&PathBuf> = Vec::new();
    for (path, md) in &roots {
        let nested = all.iter().any(|o| path.starts_with(o) && o != path);
        if nested || seen.contains(&path) {
            continue;
        }
        seen.push(path);
        candidates.extend(root_candidates(path, md, &mut excluded));
    }
    for (i, c) in candidates.iter_mut().enumerate() {
        c.id = i as u32;
    }
    excluded.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    let base = backups_root.join(sanitize(&owner.name));
    let stamp = local_stamp(now).replace(' ', "_").replace(':', "");
    let mut dest = base.join(&stamp);
    let mut i = 2;
    while dest.exists() {
        dest = base.join(format!("{stamp}_{i}"));
        i += 1;
    }
    BackupPreview { candidates, excluded, dest }
}

fn excluded(name: &str, is_dir: bool) -> bool {
    let n = name.to_lowercase();
    if is_dir {
        EXCLUDED_DIRS.contains(&n.as_str())
    } else {
        n.rsplit_once('.').is_some_and(|(_, e)| EXCLUDED_EXT.contains(&e))
    }
}

type Skip = fn(&Path, &fs::Metadata) -> bool;

/// Files (relative path, bytes) under `dir`, skipping excluded names and never following what `skip` flags (source side:
/// links and offline placeholders; our own backup: real links only, placeholders are read). Anything unreadable goes to `errs` so a backup never under-copies silently.
fn walk(dir: &Path, rel: &Path, out: &mut Vec<(PathBuf, u64)>, errs: &mut Vec<(PathBuf, String)>, skip: Skip) {
    let rd = match fs::read_dir(dir) {
        Ok(r) => r,
        Err(e) => return errs.push((dir.to_path_buf(), e.to_string())),
    };
    for e in rd {
        let e = match e {
            Ok(e) => e,
            Err(err) => {
                errs.push((dir.to_path_buf(), err.to_string()));
                continue;
            }
        };
        let md = match fs::symlink_metadata(e.path()) {
            Ok(m) => m,
            Err(err) => {
                errs.push((e.path(), err.to_string()));
                continue;
            }
        };
        if skip(&e.path(), &md) {
            continue;
        }
        let name = e.file_name();
        if excluded(&name.to_string_lossy(), md.is_dir()) {
            continue;
        }
        if md.is_dir() {
            walk(&e.path(), &rel.join(&name), out, errs, skip);
        } else {
            out.push((rel.join(&name), md.len()));
        }
    }
}

/// (folder the files are relative to, files). A single-file root is stored as `dir\<name>` with its parent as base.
fn collect(src: &Path, skip: Skip, errs: &mut Vec<(PathBuf, String)>) -> (PathBuf, Vec<(PathBuf, u64)>) {
    let mut v = Vec::new();
    match fs::symlink_metadata(src) {
        Ok(md) if link_or_cloud(src, &md) => {}
        Ok(md) if md.is_file() && excluded(&src.file_name().unwrap_or_default().to_string_lossy(), false) => {
            let _ = md;
        }
        Ok(md) if md.is_file() => {
            let parent = src.parent().unwrap_or(src).to_path_buf();
            v.push((PathBuf::from(src.file_name().unwrap_or_default()), md.len()));
            return (parent, v);
        }
        Ok(md) if md.is_dir() => walk(src, Path::new(""), &mut v, errs, skip),
        Ok(_) => {}
        Err(e) => errs.push((src.to_path_buf(), e.to_string())),
    }
    (src.to_path_buf(), v)
}

fn copy_file(from: &Path, to: &Path) -> io::Result<()> {
    if let Some(p) = to.parent() {
        fs::create_dir_all(p)?;
    }
    fs::copy(from, to).map(|_| ())
}

/// Copies exactly the candidates in `selected` (ids of `p.candidates`). `Ok(None)`: nothing selected, nothing written.
pub fn run_backup(p: &BackupPreview, selected: &[u32], owner: &Owner, install_dir: Option<&Path>, app_version: &str) -> Result<Option<Manifest>, BackupError> {
    if selected.iter().any(|id| !p.candidates.iter().any(|c| c.id == *id)) {
        return Err(BackupError::Io(SOURCES_CHANGED.into()));
    }
    // Duplicate ids are harmless: each candidate is copied once, in list order.
    let chosen: Vec<&BackupCandidate> = p.candidates.iter().filter(|c| selected.contains(&c.id)).collect();
    if chosen.is_empty() {
        return Ok(None);
    }
    // create_dir (not _all) on the dated folder: never mix into an existing backup.
    if let Some(parent) = p.dest.parent() {
        fs::create_dir_all(parent).map_err(|e| BackupError::Io(e.to_string()))?;
    }
    fs::create_dir(&p.dest).map_err(|e| BackupError::Io(e.to_string()))?;
    let mut failed = Vec::new();
    let mut entries: Vec<BackupEntry> = Vec::new();
    for c in &chosen {
        // A group is one row but one entry per member path.
        let parts: Vec<BackupCandidate> = match &c.kind {
            CandKind::Group(ms) => ms
                .iter()
                .map(|m| BackupCandidate { kind: if m.is_dir() { CandKind::Dir } else { CandKind::File }, path: m.clone(), ..(*c).clone() })
                .collect(),
            _ => vec![(*c).clone()],
        };
        for part in &parts {
            let (base_src, files) = gather(part, &mut failed);
            if files.is_empty() {
                continue; // nothing to copy (everything excluded): no empty entry, nothing to verify
            }
            let dir = (entries.len() + 1).to_string();
            let (n, b) = (files.len() as u64, files.iter().map(|f| f.1).sum());
            for (rel, _) in &files {
                if let Err(e) = copy_file(&base_src.join(rel), &p.dest.join(&dir).join(rel)) {
                    failed.push((base_src.join(rel), e.to_string()));
                }
            }
            let (kind, original) = match part.kind {
                CandKind::File => (EntryKind::File, part.path.clone()),
                _ => (EntryKind::Dir, base_src),
            };
            entries.push(BackupEntry { dir, original, kind, files: n, bytes: b });
        }
    }
    if !failed.is_empty() {
        return Err(BackupError::Copy { failed });
    }
    if entries.is_empty() {
        let _ = fs::remove_dir(&p.dest);
        return Err(BackupError::Io("백업할 파일이 없습니다".into()));
    }
    if !verify(&p.dest, &entries) {
        return Err(BackupError::Verify);
    }
    let name = p.dest.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let created_at = match (name.get(..10), name.get(11..15)) {
        (Some(d), Some(t)) if t.len() == 4 => format!("{d} {}:{}", &t[..2], &t[2..]),
        _ => name,
    };
    let m = Manifest {
        version: 2,
        owner_name: owner.name.clone(),
        owner_key: owner.key.clone(),
        install_dir: install_dir.map(Path::to_path_buf),
        created_at,
        app_version: app_version.into(),
        entries,
    };
    write_manifest(&p.dest, &m)?;
    Ok(Some(m))
}

/// What we meant to copy must be exactly what is now in the backup.
fn verify(dest: &Path, entries: &[BackupEntry]) -> bool {
    entries.iter().all(|e| {
        let (mut written, mut errs) = (Vec::new(), Vec::new());
        walk(&dest.join(&e.dir), Path::new(""), &mut written, &mut errs, real_link);
        errs.is_empty() && written.len() as u64 == e.files && written.iter().map(|f| f.1).sum::<u64>() == e.bytes
    })
}

fn write_manifest(dest: &Path, m: &Manifest) -> Result<(), BackupError> {
    let json = serde_json::to_string_pretty(&Disk::from(m)).map_err(|e| BackupError::Io(e.to_string()))?;
    fs::write(dest.join("manifest.json"), json).map_err(|e| BackupError::Io(e.to_string()))
}

/// The uninstaller only runs when there was nothing to back up or the backup verified.
pub fn backup_then_uninstall(
    p: &BackupPreview,
    selected: &[u32],
    owner: &Owner,
    install_dir: Option<&Path>,
    method: &UninstallMethod,
    app_version: &str,
    stop_waiting: &AtomicBool,
    on_run: &dyn Fn(),
) -> io::Result<Flow> {
    let manifest = match run_backup(p, selected, owner, install_dir, app_version) {
        Ok(m) => m,
        Err(e) => return Ok(Flow::BackupFailed(e)),
    };
    on_run();
    Ok(match run(method, stop_waiting) {
        Ok(outcome) => Flow::Ran { manifest, outcome },
        Err(e) => Flow::LaunchFailed { manifest, error: e.to_string() },
    })
}

fn read_manifest(dir: &Path) -> Option<Manifest> {
    let d: Disk = serde_json::from_str(&fs::read_to_string(dir.join("manifest.json")).ok()?).ok()?;
    let ok = matches!(d.version, 1 | 2)
        && d.entries.iter().all(|e| !e.dir.is_empty() && e.dir.bytes().all(|b| b.is_ascii_digit()) && e.original.is_absolute())
        && d.install_dir.as_ref().map_or(true, |p| p.is_absolute());
    ok.then(|| d.into())
}

pub fn list(backups_root: &Path) -> Vec<Listed> {
    let subdirs = |p: &Path| -> Vec<PathBuf> {
        let mut v: Vec<PathBuf> = fs::read_dir(p).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect();
        v.sort();
        v
    };
    let mut out = Vec::new();
    for owner_dir in subdirs(backups_root) {
        for path in subdirs(&owner_dir) {
            out.push(match read_manifest(&path) {
                Some(manifest) => {
                    let bytes = manifest.entries.iter().map(|e| e.bytes).sum();
                    Listed::Ok { path, manifest, bytes }
                }
                None => Listed::Broken { path },
            });
        }
    }
    out
}

/// Can we create files in `dir` (or its nearest existing ancestor) with the current rights? The probe is a uniquely
/// named file we create and delete ourselves.
/// A failed probe delete leaves a tiny `.diskgod-probe-*` file behind; ignored on purpose.
/// No existing ancestor (drive missing) counts as writable: restore then fails that entry as it always did.
/// An ancestor is probed with a folder (non-admins can often make folders but not files in e.g. `C:\`).
fn writable(dir: &Path) -> bool {
    let Some(d) = dir.ancestors().find(|a| a.is_dir()) else { return true };
    let n = SystemTime::now().duration_since(UNIX_EPOCH).map(|t| t.as_nanos()).unwrap_or(0);
    let probe = d.join(format!(".diskgod-probe-{}-{n}", std::process::id()));
    if d != dir {
        let ok = fs::create_dir(&probe).is_ok();
        if ok {
            let _ = fs::remove_dir(&probe);
        }
        return ok;
    }
    let ok = fs::OpenOptions::new().write(true).create_new(true).open(&probe).is_ok();
    if ok {
        let _ = fs::remove_file(&probe);
    }
    ok
}

pub fn restore_plan(m: &Manifest, backup_dir: &Path, scan: &Scan, attr: &Attribution, elevated: bool) -> RestorePlan {
    let blocked = |msg| RestorePlan { targets: vec![], overwrite_files: 0, expected_files: 0, blocked: Some(msg), unwritable: vec![] };
    if elevated {
        return blocked(BLOCKED_ELEVATED);
    }
    let Some(cur) = attr.owners.iter().find(|o| o.key == m.owner_key) else { return blocked(BLOCKED_MISSING) };
    let new_dir = install_dir(scan, cur);
    let (mut targets, mut unwritable) = (Vec::new(), Vec::new());
    let (mut overwrite_files, mut expected_files) = (0, 0);
    for e in &m.entries {
        let mut dst = e.original.clone();
        if let Some(old) = &m.install_dir {
            if let Ok(rel) = e.original.strip_prefix(old) {
                match &new_dir {
                    None => return blocked(BLOCKED_MISSING),
                    Some(new) if new != old => dst = new.join(rel),
                    Some(_) => {}
                }
            }
        }
        let src = backup_dir.join(&e.dir);
        // A file entry is stored as `dir/<name>`: copying that folder into the file's parent puts it back at `dst`.
        if e.kind == EntryKind::File {
            dst = dst.parent().map(Path::to_path_buf).unwrap_or(dst);
        }
        if !src.is_dir() {
            return blocked(BLOCKED_NO_BACKUP);
        }
        if !writable(&dst) {
            unwritable.push(dst);
            continue;
        }
        let mut files = Vec::new();
        walk(&src, Path::new(""), &mut files, &mut Vec::new(), real_link);
        expected_files += e.files;
        overwrite_files += files.iter().filter(|(rel, _)| dst.join(rel).exists()).count() as u64;
        targets.push((src, dst));
    }
    let blocked = (targets.is_empty() && !unwritable.is_empty()).then_some(BLOCKED_UNWRITABLE);
    RestorePlan { targets, overwrite_files, expected_files, blocked, unwritable }
}

/// Copies the backup over the targets. Ok(files written); Err((files written, per-file failures)).
pub fn restore(plan: &RestorePlan) -> Result<u64, (u64, Vec<(PathBuf, String)>)> {
    if let Some(msg) = plan.blocked {
        return Err((0, vec![(PathBuf::new(), msg.into())]));
    }
    let (mut done, mut seen, mut failed) = (0, 0, Vec::new());
    for (src, dst) in &plan.targets {
        let mut files = Vec::new();
        walk(src, Path::new(""), &mut files, &mut failed, real_link);
        seen += files.len() as u64;
        for (rel, _) in files {
            match copy_file(&src.join(&rel), &dst.join(&rel)) {
                Ok(()) => done += 1,
                Err(e) => failed.push((dst.join(&rel), e.to_string())),
            }
        }
    }
    if seen < plan.expected_files {
        failed.push((PathBuf::new(), format!("백업에 파일 {}개가 있어야 하지만 {seen}개만 찾았습니다", plan.expected_files)));
    }
    if failed.is_empty() { Ok(done) } else { Err((done, failed)) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roaming_detected_case_insensitively() {
        assert!(in_roaming(Path::new(r"C:\Users\u\appdata\ROAMING\x")));
        assert!(!in_roaming(Path::new(r"C:\Users\u\AppData\Local\Roaming")));
    }

    #[test]
    fn verify_detects_mismatch() {
        let d = tempfile::tempdir().unwrap();
        fs::create_dir_all(d.path().join("1")).unwrap();
        fs::write(d.path().join(r"1\a.ini"), b"abc").unwrap();
        let e = |files, bytes| vec![BackupEntry { dir: "1".into(), original: PathBuf::from(r"C:\x"), kind: EntryKind::Dir, files, bytes }];
        assert!(verify(d.path(), &e(1, 3)));
        assert!(!verify(d.path(), &e(2, 3)));
        assert!(!verify(d.path(), &e(1, 4)));
    }

    #[test]
    fn manifest_write_failure_is_io() {
        let d = tempfile::tempdir().unwrap();
        fs::create_dir(d.path().join("manifest.json")).unwrap();
        let m = Manifest { version: 2, owner_name: "a".into(), owner_key: "k".into(), install_dir: None, created_at: "x".into(), app_version: "1".into(), entries: vec![] };
        assert!(matches!(write_manifest(d.path(), &m), Err(BackupError::Io(_))));
    }

    #[test]
    fn reserved_names_sanitized() {
        assert_eq!(sanitize("con"), "con_");
        assert_eq!(sanitize("NUL.txt"), "NUL.txt_");
        assert_eq!(sanitize("COM1"), "COM1_");
        assert_eq!(sanitize("Foo: Bar."), "Foo_ Bar");
        assert_eq!(sanitize("COM10"), "COM10");
    }
}
