//! 정리 계획: 사용자가 고른 제안 → 모든 안전 검사(spec 5.2)를 통과한 삭제 뿌리 목록.
//! 검사는 여기 한 곳에서만 한다. 실제 삭제는 `plan()`이 만든 `CleanupPlan`만 받는다 (공개 생성자 없음).

use std::collections::HashSet;
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, FindClose, FindFirstFileW, GetFileInformationByHandle, BY_HANDLE_FILE_INFORMATION, FILE_ATTRIBUTE_OFFLINE,
    FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS, FILE_ATTRIBUTE_RECALL_ON_OPEN, FILE_ATTRIBUTE_REPARSE_POINT,
    FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT, FILE_READ_ATTRIBUTES, FILE_SHARE_DELETE, FILE_SHARE_READ,
    FILE_SHARE_WRITE, OPEN_EXISTING, WIN32_FIND_DATAW,
};

use crate::attribution::rules::{disposition_for, is_database_log, is_db_marker, is_virtual_disk, system_items, vdisk_under, Disposition};
use crate::attribution::{norm, Attribution, Context};
use crate::scan::{wide, wof_allocated, NodeId, NodeKind, Scan};
use crate::suggest::{SuggestKind, Suggestion};

const R_NOT_DELETABLE: &str = "지울 수 없는 항목";
const R_GONE: &str = "이미 없음";
const R_LINK: &str = "링크 또는 클라우드 파일";
const R_OUTSIDE: &str = "항목 밖 경로";
const R_PROTECTED: &str = "보호 영역";
const R_OTHER_USER: &str = "다른 사용자 폴더";
const R_CHANGED: &str = "판정이 바뀜";
const R_OVERLAP: &str = "다른 항목과 겹침";

/// Profile sub-folders that must never be a delete root themselves (their insides may hold roots).
const PROFILE_SUBS: [&str; 12] = [
    "Documents",
    "Desktop",
    "Downloads",
    "Pictures",
    "Music",
    "Videos",
    "Saved Games",
    r"Documents\My Games",
    "AppData",
    r"AppData\Local",
    r"AppData\Roaming",
    r"AppData\LocalLow",
];

pub struct CleanupContext {
    pub volume_root: PathBuf,
    pub current_profile: PathBuf,
    pub all_profiles: Vec<PathBuf>,
    pub onedrive_roots: Vec<PathBuf>,
    /// The current user's real Documents / Saved Games (see `attribution::known_folders`).
    pub documents: Option<PathBuf>,
    pub saved_games: Option<PathBuf>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RootMode {
    /// ① 폴더: 안쪽만 지우고 폴더 자신은 남긴다.
    Contents,
    /// ① 파일, ② 폴더: 통째로.
    Whole,
}

#[derive(Debug)]
pub struct PlanRoot {
    pub path: PathBuf,
    /// The owner location the root was checked against (execute re-checks links from here down).
    pub anchor: PathBuf,
    /// Folder (true) or file at plan time; execute rejects a swap.
    pub is_dir: bool,
    pub mode: RootMode,
    pub item_key: String,
    pub expected_bytes: u64,
    pub files: u64,
    pub dirs: u64,
}

#[derive(Debug)]
pub struct PlanItem {
    pub key: String,
    pub name: String,
    /// "removable" | "rebuildable"
    pub group: &'static str,
    pub expected_bytes: u64,
    pub files: u64,
    pub dirs: u64,
    /// ② used within idle_days (`Suggestion::recent`): days since last use.
    pub recent_days: Option<u64>,
    pub onedrive: bool,
}

#[derive(Debug)]
pub struct Rejected {
    pub path: PathBuf,
    pub item_key: String,
    pub reason: &'static str,
}

/// Only `plan()` builds one: no public fields, constructor, Default, Clone or Deserialize.
#[derive(Debug)]
pub struct CleanupPlan {
    items: Vec<PlanItem>,
    roots: Vec<PlanRoot>,
    rejected: Vec<Rejected>,
    /// The scanned volume's cluster size: execute reports freed bytes on the scan's basis.
    cluster: u64,
}

impl CleanupPlan {
    pub fn items(&self) -> &[PlanItem] {
        &self.items
    }
    pub fn roots(&self) -> &[PlanRoot] {
        &self.roots
    }
    pub fn rejected(&self) -> &[Rejected] {
        &self.rejected
    }
    pub fn expected_bytes(&self) -> u64 {
        self.roots.iter().map(|r| r.expected_bytes).sum()
    }
}

/// `p` is `base` or inside it (both `norm`ed: lowercase, `\`, no trailing separator).
fn under(p: &str, base: &str) -> bool {
    !base.is_empty() && (p == base || p.strip_prefix(base).is_some_and(|r| r.starts_with('\\')))
}

/// Allow-list: the only reparse tags a delete may pass are the cloud-files family (IO_REPARSE_TAG_CLOUD_0..F,
/// e.g. a hydrated OneDrive folder). Junctions, symlinks and unknown tags are not.
pub(crate) fn cloud_tag(tag: u32) -> bool {
    tag & 0xFFFF_0FFF == 0x9000_001A
}

/// Reparse tag of `p` without opening it (no handle, so no cloud recall). None = could not read.
fn reparse_tag(p: &Path) -> Option<u32> {
    let w = wide(p);
    // SAFETY: `w` is NUL-terminated; `d` is a plain out-struct; the find handle is closed below.
    unsafe {
        let mut d: WIN32_FIND_DATAW = std::mem::zeroed();
        let h = FindFirstFileW(w.as_ptr(), &mut d);
        if h == INVALID_HANDLE_VALUE {
            return None;
        }
        FindClose(h);
        (d.dwFileAttributes & FILE_ATTRIBUTE_REPARSE_POINT != 0).then_some(d.dwReserved0)
    }
}

/// True when `p` (with `m` from `symlink_metadata`) must be neither followed nor deleted: a link,
/// a non-cloud reparse point, or a cloud placeholder that is not fully local. Fails closed.
/// ponytail: the cloud-tag allow path is only checked by hand (a hydrated OneDrive folder); tests cannot make cloud tags.
pub(crate) fn link_or_cloud(p: &Path, m: &std::fs::Metadata) -> bool {
    const PLACEHOLDER: u32 = FILE_ATTRIBUTE_RECALL_ON_OPEN | FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS | FILE_ATTRIBUTE_OFFLINE;
    let a = m.file_attributes();
    if m.file_type().is_symlink() || a & PLACEHOLDER != 0 {
        return true;
    }
    a & FILE_ATTRIBUTE_REPARSE_POINT != 0 && !reparse_tag(p).is_some_and(cloud_tag)
}

/// Like `link_or_cloud` but cloud placeholders (online-only OneDrive files) are NOT links: reading them hydrates them.
/// For walking our own backup folder, which lives in OneDrive Documents. Fails closed on other reparse points.
pub(crate) fn real_link(p: &Path, m: &std::fs::Metadata) -> bool {
    m.file_type().is_symlink() || (m.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 && !reparse_tag(p).is_some_and(cloud_tag))
}

struct Guard {
    exact: HashSet<String>,
    inside: Vec<String>,
    forced_user_data: Vec<String>,
    other_profiles: Vec<String>,
    onedrive: Vec<String>,
}

impl Guard {
    fn new(ctx: &CleanupContext) -> Guard {
        let vr = &ctx.volume_root;
        let mut exact: HashSet<String> =
            ["", "Users", "Program Files", "Program Files (x86)", "ProgramData"].iter().map(|d| norm(&vr.join(d))).collect();
        let mut forced_user_data = Vec::new();
        let cur = norm(&ctx.current_profile);
        let profiles = ctx.all_profiles.iter().chain(Some(&ctx.current_profile)).filter(|p| !p.as_os_str().is_empty());
        for p in profiles {
            exact.insert(norm(p));
            exact.extend(PROFILE_SUBS.iter().map(|s| norm(&p.join(s))));
            // attribution's forced user data (Saved Games, Documents\My Games)
            forced_user_data.extend([norm(&p.join("Saved Games")), norm(&p.join(r"Documents\My Games"))]);
        }
        // A5: the current user's real Documents / Saved Games (may be in OneDrive or outside the profile)
        let known = |p: &Option<PathBuf>| p.as_ref().filter(|p| !p.as_os_str().is_empty()).map(|p| p.to_path_buf());
        if let Some(d) = known(&ctx.documents) {
            let mg = norm(&d.join("My Games"));
            exact.extend([norm(&d), mg.clone()]);
            forced_user_data.push(mg);
        }
        if let Some(sg) = known(&ctx.saved_games) {
            exact.insert(norm(&sg));
            forced_user_data.push(norm(&sg));
        }
        let onedrive: Vec<String> = ctx.onedrive_roots.iter().filter(|p| !p.as_os_str().is_empty()).map(|p| norm(p)).collect();
        exact.extend(onedrive.iter().cloned());
        let mut inside = vec![norm(&vr.join("Windows"))];
        inside.extend(system_items().iter().map(|(k, _)| norm(&vr.join(k))));
        let other_profiles = ctx.all_profiles.iter().map(|p| norm(p)).filter(|p| *p != cur).collect();
        Guard { exact, inside, forced_user_data, other_profiles, onedrive }
    }
}

/// First disposition met walking down from `loc` to `root`'s parent is user data (attribution's inheritance).
fn inside_user_data(scan: &Scan, loc: NodeId, root: NodeId) -> Option<bool> {
    let mut chain = Vec::new();
    let mut cur = root;
    while cur != loc {
        cur = scan.nodes[cur as usize].parent?;
        chain.push(cur);
    }
    for &n in chain.iter().rev() {
        if let Some(h) = disposition_for(Path::new(&*scan.nodes[n as usize].name), true) {
            return Some(h.disposition == Disposition::UserData);
        }
    }
    Some(false)
}

/// (files, dirs) under `root` (dirs include `root` itself), or None when another location sits inside.
fn count(scan: &Scan, root: NodeId, locations: &HashSet<NodeId>) -> Option<(u64, u64)> {
    let (mut files, mut dirs, mut stack) = (0, 0, vec![root]);
    while let Some(id) = stack.pop() {
        if id != root && locations.contains(&id) {
            return None;
        }
        let n = &scan.nodes[id as usize];
        match n.kind {
            NodeKind::File => files += 1,
            NodeKind::Dir => dirs += 1,
            _ => {}
        }
        stack.extend_from_slice(&n.children);
    }
    Some((files, dirs))
}

struct Cand {
    path: PathBuf,
    anchor: PathBuf,
    is_dir: bool,
    key: String,
    mode: RootMode,
    bytes: u64,
    files: u64,
    dirs: u64,
    pick: usize,
}

/// `is_database_log` judged from the siblings on disk now; an unreadable folder counts as a database (fails closed).
fn database_log_on_disk(p: &Path) -> bool {
    let name = p.file_name().map(|n| n.to_string_lossy()).unwrap_or_default();
    match p.parent().map(std::fs::read_dir) {
        Some(Ok(it)) => {
            let sib: Vec<String> = it.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
            is_database_log(&name, sib.iter().map(String::as_str))
        }
        _ => name.to_ascii_lowercase().ends_with(".log"),
    }
}

/// The scan subtree under `root` holds a database marker file (attribution never makes such a folder a root).
fn holds_db_marker(scan: &Scan, root: NodeId) -> bool {
    let mut stack = vec![root];
    while let Some(id) = stack.pop() {
        let n = &scan.nodes[id as usize];
        if n.kind == NodeKind::File && is_db_marker(&n.name) {
            return true;
        }
        stack.extend_from_slice(&n.children);
    }
    false
}

/// Runs every check of spec 5.2 on each root; failures go to `rejected` with the reason.
fn check(scan: &Scan, attr: &Attribution, s: &Suggestion, root: NodeId, g: &Guard, locations: &HashSet<NodeId>) -> Result<Cand, &'static str> {
    // 1. ① or a deletable ②, with an owner
    let removable = match s.kind {
        SuggestKind::Removable { .. } => true,
        SuggestKind::Rebuildable { deletable: true, .. } => false,
        _ => return Err(R_NOT_DELETABLE),
    };
    let owner = s.owner.and_then(|id| attr.owners.iter().find(|o| o.id == id)).ok_or(R_NOT_DELETABLE)?;
    let node = scan.nodes.get(root as usize).ok_or(R_OUTSIDE)?;
    let path = scan.path_of(root);
    // 2. still on disk (any metadata error is treated as gone)
    let meta = std::fs::symlink_metadata(&path).map_err(|_| R_GONE)?;
    // 3. not a link / reparse point / cloud placeholder
    if link_or_cloud(&path, &meta) {
        return Err(R_LINK);
    }
    // 4. inside the item's owner location (② location item: that location only)
    let allowed: Vec<NodeId> = match s.kind {
        SuggestKind::Rebuildable { project: false, .. } => vec![s.node],
        _ => owner.locations.iter().map(|l| l.node).collect(),
    };
    let p = norm(&path);
    let loc = allowed
        .into_iter()
        .filter(|&l| owner.locations.iter().any(|x| x.node == l))
        .map(|l| (l, norm(&scan.path_of(l))))
        .filter(|(_, lp)| under(&p, lp))
        .max_by_key(|(_, lp)| lp.len())
        .ok_or(R_OUTSIDE)?;
    // 3b. nothing between the location and the root became a link after the scan
    let mut a = path.parent();
    while let Some(dir) = a.filter(|d| under(&norm(d), &loc.1)) {
        if std::fs::symlink_metadata(dir).map_or(true, |m| link_or_cloud(dir, &m)) {
            return Err(R_LINK);
        }
        a = dir.parent();
    }
    // 5. protected areas
    let user_data = g.forced_user_data.iter().any(|b| under(&p, b))
        || (removable && inside_user_data(scan, loc.0, root).unwrap_or(true));
    if g.exact.contains(&p)
        || g.inside.iter().any(|b| under(&p, b))
        || user_data
        || (!node.is_dir && is_virtual_disk(&node.name))
    {
        return Err(R_PROTECTED);
    }
    // 6. another user's profile
    if g.other_profiles.iter().any(|b| under(&p, b)) {
        return Err(R_OTHER_USER);
    }
    // 7. still the same kind on disk, and ① still judged removable by its name
    if meta.is_dir() != node.is_dir
        || (removable
            && (!disposition_for(Path::new(&*node.name), node.is_dir).is_some_and(|h| h.disposition == Disposition::Removable)
                || (!node.is_dir && database_log_on_disk(&path))
                || (node.is_dir && holds_db_marker(scan, root))))
    {
        return Err(R_CHANGED);
    }
    // R1: no other item's location inside the root
    let (files, dirs) = count(scan, root, locations).ok_or(R_OVERLAP)?;
    let mode = if removable && node.is_dir { RootMode::Contents } else { RootMode::Whole };
    let dirs = if mode == RootMode::Contents { dirs - 1 } else { dirs };
    let anchor = scan.path_of(loc.0);
    Ok(Cand { path, anchor, is_dir: node.is_dir, key: s.key.clone(), mode, bytes: node.allocated.saturating_sub(vdisk_under(scan, root)), files, dirs, pick: 0 })
}

pub fn plan(scan: &Scan, attr: &Attribution, picks: &[&Suggestion], ctx: &CleanupContext) -> CleanupPlan {
    let g = Guard::new(ctx);
    let locations: HashSet<NodeId> = attr.owners.iter().flat_map(|o| o.locations.iter().map(|l| l.node)).collect();
    let mut rejected = Vec::new();
    let mut cands = Vec::new();
    for (pick, s) in picks.iter().enumerate() {
        for &root in &s.roots {
            let path = if (root as usize) < scan.nodes.len() { scan.path_of(root) } else { PathBuf::new() };
            match check(scan, attr, s, root, &g, &locations) {
                Ok(c) => cands.push(Cand { pick, ..c }),
                Err(reason) => rejected.push(Rejected { path, item_key: s.key.clone(), reason }),
            }
        }
    }
    // Overlap: keep only the outermost root (shorter paths first; equal paths keep the first pick).
    cands.sort_by_key(|c| (norm(&c.path).len(), c.pick));
    let mut kept: HashSet<String> = HashSet::new();
    cands.retain(|c| {
        let p = norm(&c.path);
        let covered = p.match_indices('\\').any(|(i, _)| kept.contains(&p[..i])) || kept.contains(&p);
        !covered && kept.insert(p)
    });
    cands.sort_by_key(|c| c.pick);
    let mut items = Vec::new();
    for (pick, s) in picks.iter().enumerate() {
        let mine: Vec<&Cand> = cands.iter().filter(|c| c.pick == pick).collect();
        if mine.is_empty() {
            continue;
        }
        let (group, recent_days) = match s.kind {
            // only a deletable row used within idle_days is "recent"
            SuggestKind::Rebuildable { idle_days, deletable, .. } => ("rebuildable", idle_days.filter(|_| deletable && s.recent)),
            _ => ("removable", None),
        };
        items.push(PlanItem {
            key: s.key.clone(),
            name: s.name.clone(),
            group,
            expected_bytes: mine.iter().map(|c| c.bytes).sum(),
            files: mine.iter().map(|c| c.files).sum(),
            dirs: mine.iter().map(|c| c.dirs).sum(),
            recent_days,
            onedrive: mine.iter().any(|c| g.onedrive.iter().any(|o| under(&norm(&c.path), o))),
        });
    }
    let roots = cands
        .into_iter()
        .map(|c| PlanRoot { path: c.path, anchor: c.anchor, is_dir: c.is_dir, mode: c.mode, item_key: c.key, expected_bytes: c.bytes, files: c.files, dirs: c.dirs })
        .collect();
    CleanupPlan { items, roots, rejected, cluster: scan.volume.cluster_size }
}

/// USERPROFILE, the OneDrive environment variables, and the volume's profile list.
pub fn default_context(scan: &Scan) -> CleanupContext {
    let volume_root = crate::volume::volume_root(&scan.root_path).unwrap_or_else(|_| scan.root_path.clone());
    let env = |k: &str| std::env::var_os(k).map(PathBuf::from).filter(|p| !p.as_os_str().is_empty());
    let mut onedrive_roots: Vec<PathBuf> = ["OneDrive", "OneDriveConsumer", "OneDriveCommercial"].iter().filter_map(|k| env(k)).collect();
    onedrive_roots.sort();
    onedrive_roots.dedup();
    let (documents, saved_games) = crate::attribution::known_folders();
    CleanupContext {
        documents,
        saved_games,
        all_profiles: Context::for_volume(&volume_root).user_profiles,
        // missing USERPROFILE: every profile counts as another user's
        current_profile: env("USERPROFILE").unwrap_or_default(),
        volume_root,
        onedrive_roots,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SkipReason {
    InUse,
    Denied,
    Link,
    VirtualDisk,
    Other,
}

#[derive(Debug)]
pub struct Skipped {
    pub path: PathBuf,
    pub reason: SkipReason,
    pub detail: String,
}

#[derive(Debug)]
pub struct ItemResult {
    pub key: String,
    pub freed: u64,
    pub files_deleted: u64,
    /// Empty folders that could not be removed (not counted as skipped files).
    pub left_dirs: u64,
    pub skipped: Vec<Skipped>,
}

#[derive(Debug)]
pub struct CleanupResult {
    pub items: Vec<ItemResult>,
    pub freed: u64,
    pub stopped: bool,
}

fn skip_io(path: &Path, e: &std::io::Error) -> Skipped {
    let reason = match e.raw_os_error() {
        Some(32 | 33) => SkipReason::InUse,
        Some(5) => SkipReason::Denied,
        _ => SkipReason::Other,
    };
    Skipped { path: path.to_path_buf(), reason, detail: e.to_string() }
}

fn skip(path: &Path, reason: SkipReason, detail: &str) -> Skipped {
    Skipped { path: path.to_path_buf(), reason, detail: detail.into() }
}

/// Hard-link count of `p` (the link itself, never its target). None = could not open or read.
fn link_count(p: &Path) -> Option<u32> {
    let w = wide(p);
    // SAFETY: `w` is NUL-terminated; attribute-only access, every share mode.
    let h = unsafe {
        CreateFileW(
            w.as_ptr(),
            FILE_READ_ATTRIBUTES,
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
            std::ptr::null(),
            OPEN_EXISTING,
            FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_BACKUP_SEMANTICS,
            std::ptr::null_mut(),
        )
    };
    if h == INVALID_HANDLE_VALUE {
        return None;
    }
    // SAFETY: `h` is valid; `info` is a correctly sized out-struct; `h` is closed exactly once.
    unsafe {
        let mut info: BY_HANDLE_FILE_INFORMATION = std::mem::zeroed();
        let ok = GetFileInformationByHandle(h, &mut info);
        CloseHandle(h);
        (ok != 0).then_some(info.nNumberOfLinks)
    }
}

/// Bytes a delete of `p` frees, on the scan's basis (cluster-rounded allocation), read right before it.
/// A file with other hard links frees nothing until its last name goes; unknown counts as 0 (never over-report).
fn freed_by(p: &Path, len: u64, cluster: u64) -> u64 {
    if link_count(p) != Some(1) {
        return 0;
    }
    let c = cluster.max(1);
    wof_allocated(p, c).unwrap_or(len.div_ceil(c) * c)
}

/// Deletes one file already checked to be no link; clears read-only first and restores it on failure.
fn delete_file(p: &Path, m: &std::fs::Metadata, cluster: u64) -> std::io::Result<u64> {
    let size = freed_by(p, m.len(), cluster);
    let ro = m.permissions().readonly();
    if ro {
        let mut perm = m.permissions();
        perm.set_readonly(false);
        std::fs::set_permissions(p, perm)?;
    }
    std::fs::remove_file(p).map(|_| size).inspect_err(|_| {
        if ro {
            let _ = std::fs::set_permissions(p, m.permissions());
        }
    })
}

/// Re-checks a root just before touching it (TOCTOU): still there, same kind, and neither it nor any
/// ancestor up to its anchor became a link or cloud placeholder.
fn recheck(root: &PlanRoot) -> Result<std::fs::Metadata, Skipped> {
    let m = std::fs::symlink_metadata(&root.path).map_err(|e| skip(&root.path, SkipReason::Other, &e.to_string()))?;
    if link_or_cloud(&root.path, &m) {
        return Err(skip(&root.path, SkipReason::Link, R_LINK));
    }
    if m.is_dir() != root.is_dir {
        return Err(skip(&root.path, SkipReason::Other, R_CHANGED));
    }
    let mut a = root.path.parent();
    while let Some(dir) = a.filter(|d| d.starts_with(&root.anchor)) {
        match std::fs::symlink_metadata(dir) {
            Ok(dm) if !link_or_cloud(dir, &dm) => {}
            Ok(_) => return Err(skip(&root.path, SkipReason::Link, R_LINK)),
            Err(e) => return Err(skip(&root.path, SkipReason::Other, &e.to_string())),
        }
        a = dir.parent();
    }
    Ok(m)
}

struct Run<'a> {
    cancel: &'a AtomicBool,
    progress: &'a (dyn Fn(u64) + Sync),
    cluster: u64,
    total: u64,
    stopped: bool,
}

impl Run<'_> {
    /// One file (not a link): false = cancelled, stop everything.
    fn file(&mut self, p: &Path, m: &std::fs::Metadata, out: &mut ItemResult) -> bool {
        if self.cancel.load(Ordering::Relaxed) {
            self.stopped = true;
            return false;
        }
        if p.file_name().is_some_and(|n| is_virtual_disk(&n.to_string_lossy())) {
            out.skipped.push(skip(p, SkipReason::VirtualDisk, "가상 디스크"));
            return true;
        }
        match delete_file(p, m, self.cluster) {
            Ok(n) => {
                out.freed += n;
                out.files_deleted += 1;
                self.total += 1;
                if self.total % 256 == 0 {
                    (self.progress)(self.total);
                }
            }
            Err(e) => out.skipped.push(skip_io(p, &e)),
        }
        true
    }

    /// One plan root: false = cancelled.
    fn root(&mut self, root: &PlanRoot, out: &mut ItemResult) -> bool {
        let m = match recheck(root) {
            Ok(m) => m,
            Err(s) => {
                out.skipped.push(s);
                return true;
            }
        };
        if !root.is_dir {
            return self.file(&root.path, &m, out);
        }
        // Post-order walk: (dir, children done). Dirs on the stack were checked to be no link.
        // ponytail: path-based, so a swap between a check and its read_dir/remove_file/remove_dir is still a
        // (tiny) race; upgrade = handle-based walk and delete (open with FILE_FLAG_OPEN_REPARSE_POINT, enumerate
        // and delete via the handle with SetFileInformationByHandle(FileDispositionInfoEx)).
        let mut stack = vec![(root.path.clone(), false)];
        while let Some((dir, done)) = stack.pop() {
            if done {
                if dir != root.path || root.mode == RootMode::Whole {
                    // ERROR_DIR_NOT_EMPTY: something inside was skipped; the folder stays silently.
                    // Any other failure: an empty folder we could not remove, counted apart from skipped files.
                    if let Err(e) = std::fs::remove_dir(&dir) {
                        if e.raw_os_error() != Some(145) && e.kind() != std::io::ErrorKind::NotFound {
                            out.left_dirs += 1;
                        }
                    }
                }
                continue;
            }
            // re-check right before reading the folder: it may have been swapped for a junction
            match std::fs::symlink_metadata(&dir) {
                Ok(dm) if dm.is_dir() && !link_or_cloud(&dir, &dm) => {}
                Ok(_) => {
                    out.skipped.push(skip(&dir, SkipReason::Link, R_LINK));
                    continue;
                }
                Err(e) => {
                    out.skipped.push(skip_io(&dir, &e));
                    continue;
                }
            }
            let entries: Vec<_> = match std::fs::read_dir(&dir) {
                Ok(it) => it.collect(),
                Err(e) => {
                    out.skipped.push(skip_io(&dir, &e));
                    continue;
                }
            };
            // ① contents root: a folder that holds a database now (store appeared after the scan) stays whole
            if root.mode == RootMode::Contents
                && entries.iter().flatten().any(|en| en.file_type().is_ok_and(|t| t.is_file()) && is_db_marker(&en.file_name().to_string_lossy()))
            {
                out.skipped.push(skip(&dir, SkipReason::Other, "데이터베이스 폴더"));
                continue;
            }
            stack.push((dir, true));
            for entry in entries {
                let p = match entry {
                    Ok(en) => en.path(),
                    Err(e) => {
                        out.skipped.push(skip_io(&stack.last().unwrap().0, &e));
                        continue;
                    }
                };
                let em = match std::fs::symlink_metadata(&p) {
                    Ok(em) => em,
                    Err(e) => {
                        out.skipped.push(skip_io(&p, &e));
                        continue;
                    }
                };
                if link_or_cloud(&p, &em) {
                    out.skipped.push(skip(&p, SkipReason::Link, R_LINK));
                } else if em.is_dir() {
                    stack.push((p, false));
                } else if !self.file(&p, &em, out) {
                    return false;
                }
            }
        }
        true
    }
}

/// Deletes, file by file, exactly what `plan` holds. Never follows links; never uses `remove_dir_all`.
pub fn execute(plan: &CleanupPlan, cancel: &AtomicBool, progress: &(dyn Fn(u64) + Sync)) -> CleanupResult {
    let mut items: Vec<ItemResult> =
        plan.items.iter().map(|i| ItemResult { key: i.key.clone(), freed: 0, files_deleted: 0, left_dirs: 0, skipped: Vec::new() }).collect();
    let mut run = Run { cancel, progress, cluster: plan.cluster, total: 0, stopped: false };
    for root in &plan.roots {
        let Some(out) = items.iter_mut().find(|i| i.key == root.item_key) else { continue };
        if !run.root(root, out) {
            break;
        }
    }
    progress(run.total);
    let freed = items.iter().map(|i| i.freed).sum();
    CleanupResult { items, freed, stopped: run.stopped }
}

#[cfg(test)]
mod tests {
    use super::cloud_tag;

    #[test]
    fn only_cloud_reparse_tags_allowed() {
        assert!(cloud_tag(0x9000_001A) && cloud_tag(0x9000_601A) && cloud_tag(0x9000_F01A));
        for t in [0xA000_0003u32, 0xA000_000C, 0x8000_0017, 0x0000_0000, 0x9000_001B, 0xB000_001A] {
            assert!(!cloud_tag(t), "{t:#x}");
        }
    }
}
