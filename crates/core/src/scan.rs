use crate::dirinfo::{read_dir_entries, DirEntryInfo};
use crate::system::{system_item_for, SystemItem};
use crate::volume::{is_ntfs, mft_size, volume_info, volume_root, VolumeInfo};
use std::collections::HashSet;
use std::fs::Metadata;
use std::io;
use std::os::windows::ffi::OsStrExt;
use windows_sys::Win32::Foundation::{CloseHandle, GetLastError, SetLastError, INVALID_HANDLE_VALUE};
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, FileStandardInfo, GetCompressedFileSizeW, GetFileInformationByHandleEx,
    FILE_FLAG_BACKUP_SEMANTICS, FILE_READ_ATTRIBUTES, FILE_SHARE_DELETE, FILE_SHARE_READ,
    FILE_SHARE_WRITE, FILE_STANDARD_INFO, OPEN_EXISTING,
};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

pub type NodeId = u32;

/// FILETIME (100ns ticks since 1601) to SystemTime; 0 means unknown.
pub fn filetime_to_system(ft: u64) -> Option<SystemTime> {
    const EPOCH_DIFF_SECS: u64 = 11_644_473_600; // 1601 -> 1970
    let secs = (ft / 10_000_000).checked_sub(EPOCH_DIFF_SECS)?; // pre-1970 treated as unknown
    SystemTime::UNIX_EPOCH.checked_add(std::time::Duration::new(secs, (ft % 10_000_000) as u32 * 100))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NodeKind {
    File,
    Dir,
    /// Name-surrogate reparse point (junction or symlink); size not included.
    Link,
    /// Folder that could not be opened.
    Denied,
}

pub struct Node {
    pub name: Box<str>,
    pub parent: Option<NodeId>,
    pub is_dir: bool, // == (kind == Dir)
    pub kind: NodeKind,
    pub logical: u64,
    pub allocated: u64,
    /// Own last-write FILETIME (100ns since 1601); 0 = unknown. Not aggregated into parents.
    pub modified: u64,
    pub children: Vec<NodeId>,
}

pub struct Scan {
    pub nodes: Vec<Node>,
    pub skipped: Vec<PathBuf>,
    pub volume: VolumeInfo,
    pub root_path: PathBuf,
    pub finished_at: SystemTime,
    /// $MFT size; 0 unless the scan root is an NTFS volume root. Not part of the scanned total.
    pub mft: u64,
    pub is_volume_root: bool,
}

impl Scan {
    pub const ROOT: NodeId = 0;

    pub fn scanned_allocated(&self) -> u64 {
        self.nodes[Self::ROOT as usize].allocated
    }

    /// Only meaningful when the scan root is a volume root.
    pub fn unscannable(&self) -> u64 {
        self.volume.used().saturating_sub(self.scanned_allocated())
    }

    /// Used space that neither the scan nor the MFT explains; 0 unless scanning a volume root.
    pub fn unexplained(&self) -> u64 {
        if !self.is_volume_root {
            return 0;
        }
        self.unscannable().saturating_sub(self.mft)
    }

    pub fn system_item(&self, id: NodeId) -> Option<&'static SystemItem> {
        if !self.is_volume_root {
            return None;
        }
        system_item_for(self.path_of(id).strip_prefix(&self.root_path).ok()?)
    }

    pub fn path_of(&self, id: NodeId) -> PathBuf {
        let mut names = Vec::new();
        let mut cur = id;
        while let Some(p) = self.nodes[cur as usize].parent {
            names.push(&*self.nodes[cur as usize].name);
            cur = p;
        }
        let mut path = self.root_path.clone();
        path.extend(names.into_iter().rev());
        path
    }

    pub fn children_by_size(&self, id: NodeId) -> Vec<NodeId> {
        let mut v = self.nodes[id as usize].children.clone();
        // id tiebreak keeps the order deterministic
        v.sort_by_key(|&c| (std::cmp::Reverse(self.nodes[c as usize].allocated), c));
        v
    }
}

/// True for real directories only. On Windows, std's `is_symlink()` is true exactly for
/// name-surrogate reparse points (symlinks and junctions) and false for other reparse tags
/// such as OneDrive cloud placeholders, so those folders are still traversed.
/// `meta` must come from `symlink_metadata`.
pub fn should_descend(meta: &Metadata) -> bool {
    meta.is_dir() && !meta.file_type().is_symlink()
}

struct DirResult {
    failed: bool,
    entries: Vec<DirEntryInfo>,       // sorted by name
    subs: Vec<Option<DirResult>>,     // aligned with entries; Some for traversed dirs
}

const IO_REPARSE_TAG_WOF: u32 = 0x8000_0017;

/// NUL-terminated UTF-16 for Win32 calls. An absolute drive path (`C:\...`) gets the `\\?\` prefix so it
/// works past MAX_PATH (LongPathsEnabled may be off); verbatim, UNC and relative paths pass unchanged.
pub(crate) fn wide(p: &Path) -> Vec<u16> {
    let disk = matches!(p.components().next(), Some(std::path::Component::Prefix(x)) if matches!(x.kind(), std::path::Prefix::Disk(_)));
    let prefix = if disk && p.is_absolute() { r"\\?\" } else { "" };
    let path = p.as_os_str().encode_wide().map(|c| if prefix.is_empty() || c != b'/' as u16 { c } else { b'\\' as u16 });
    prefix.encode_utf16().chain(path).chain(Some(0)).collect()
}

/// Real on-disk size of a WOF (CompactOS) file; dir entries report 0 for these.
pub(crate) fn wof_allocated(path: &Path, cluster: u64) -> Option<u64> {
    let w = wide(path);
    let mut high = 0u32;
    // SAFETY: w is NUL-terminated; high is a valid out-pointer.
    let low = unsafe {
        SetLastError(0);
        GetCompressedFileSizeW(w.as_ptr(), &mut high)
    };
    if low == u32::MAX && unsafe { GetLastError() } != 0 {
        return None;
    }
    let n = (high as u64) << 32 | low as u64;
    Some(n.div_ceil(cluster.max(1)) * cluster.max(1))
}

/// Current (logical, allocated) read through a handle; dir entries lag for files held open for write.
fn handle_sizes(path: &Path) -> Option<(u64, u64)> {
    let w = wide(path);
    // SAFETY: w is NUL-terminated.
    let h = unsafe {
        CreateFileW(
            w.as_ptr(),
            FILE_READ_ATTRIBUTES,
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
            std::ptr::null(),
            OPEN_EXISTING,
            FILE_FLAG_BACKUP_SEMANTICS,
            std::ptr::null_mut(),
        )
    };
    if h == INVALID_HANDLE_VALUE {
        return None;
    }
    let mut info: FILE_STANDARD_INFO = unsafe { std::mem::zeroed() };
    // SAFETY: h is valid; info is a correctly sized out-buffer.
    let ok = unsafe {
        GetFileInformationByHandleEx(
            h,
            FileStandardInfo,
            (&mut info as *mut FILE_STANDARD_INFO).cast(),
            std::mem::size_of::<FILE_STANDARD_INFO>() as u32,
        )
    };
    // SAFETY: h was opened above and is closed exactly once, on every path.
    unsafe { CloseHandle(h) };
    (ok != 0).then(|| (info.EndOfFile as u64, info.AllocationSize as u64))
}

fn refresh(dir: &Path, e: &mut DirEntryInfo, cluster: u64) {
    if e.is_dir || e.name_surrogate {
        return;
    }
    // Measured on Win11: WOF files list alloc=0 and do NOT carry the reparse attribute in directory
    // entries, so the tag alone never fires; alloc==0 with data is the practical signal.
    if e.reparse_tag == Some(IO_REPARSE_TAG_WOF) || (e.allocated == 0 && e.logical > 0) {
        if let Some(a) = wof_allocated(&dir.join(&e.name), cluster) {
            e.allocated = a;
        }
        return;
    }
    // ponytail: extension allowlist for long-open large files; generalize if other stale cases show up.
    let long_open = Path::new(&e.name).extension().and_then(|x| x.to_str()).is_some_and(|x| {
        ["vhdx", "vhd", "vmdk", "mdf", "ldf", "edb", "db", "sqlite"].iter().any(|k| x.eq_ignore_ascii_case(k))
    });
    if long_open {
        if let Some((l, a)) = handle_sizes(&dir.join(&e.name)) {
            (e.logical, e.allocated) = (l, a);
        }
    }
}

// ponytail: recursion depth = folder depth plus nested stolen rayon jobs; the 64MB stack is reserved, not committed. Raise STACK if ever exceeded.
/// Running file count and allocated bytes; reports are serialized so callers see both rise monotonically.
struct Tally<'a> {
    files: AtomicU64,
    bytes: AtomicU64,
    report: Mutex<()>,
    on_progress: &'a (dyn Fn(u64, u64) + Sync),
}

impl Tally<'_> {
    fn report(&self) {
        // a panicking callback must not poison the lock for every other worker
        let _g = self.report.lock().unwrap_or_else(|e| e.into_inner());
        (self.on_progress)(self.files.load(Ordering::Relaxed), self.bytes.load(Ordering::Relaxed));
    }
}

fn collect(dir: &Path, cluster: u64, t: &Tally) -> DirResult {
    use rayon::prelude::*;
    let Ok(mut entries) = read_dir_entries(dir) else {
        return DirResult { failed: true, entries: vec![], subs: vec![] };
    };
    entries.sort_by(|a, b| a.name.cmp(&b.name));
    for e in &mut entries {
        refresh(dir, e, cluster);
    }
    for e in &entries {
        if !e.is_dir && !e.name_surrogate {
            // ponytail: hardlinks count once per name here (the tree dedups later), so on C:\ this can run ahead of used space; the UI caps at 99%.
            t.bytes.fetch_add(e.allocated, Ordering::Relaxed);
            if t.files.fetch_add(1, Ordering::Relaxed) % 1024 == 1023 {
                t.report(); // throttled; scan() reports the exact totals at the end
            }
        }
    }
    let subs = entries
        .par_iter()
        .map(|e| (e.is_dir && !e.name_surrogate).then(|| collect(&dir.join(&e.name), cluster, t)))
        .collect();
    DirResult { failed: false, entries, subs }
}

/// FileId is only a trustworthy hardlink key on NTFS, and never when 0 or the invalid sentinel.
fn dedups(ntfs: bool, id: u64) -> bool {
    ntfs && id != 0 && id != u64::MAX
}

/// Compares paths ignoring the verbatim prefix, case and trailing separators.
fn same_dir(a: &Path, b: &Path) -> bool {
    let n = |p: &Path| p.to_string_lossy().trim_start_matches(r"\\?\").trim_end_matches('\\').to_lowercase();
    n(a) == n(b)
}

const STACK: usize = 64 * 1024 * 1024;

/// True when `root` is the root of its volume (e.g. `C:\`), so volume used space is the scan's whole.
pub fn is_volume_root(root: &Path) -> bool {
    let walk_root = std::fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf());
    volume_root(root).is_ok_and(|v| same_dir(&v, &walk_root))
}

pub fn scan(root: &Path, on_progress: &(dyn Fn(u64) + Sync)) -> io::Result<Scan> {
    scan_progress(root, &|files, _| on_progress(files))
}

/// Like `scan`, but progress also carries the allocated bytes of the files read so far.
pub fn scan_progress(root: &Path, on_progress: &(dyn Fn(u64, u64) + Sync)) -> io::Result<Scan> {
    let volume = volume_info(root)?;
    let root_meta = std::fs::symlink_metadata(root)?;
    if !should_descend(&root_meta) {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "scan root is not a directory"));
    }
    // Verbatim (\?\) form so the raw Win32 enumeration works past MAX_PATH.
    let walk_root = std::fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf());
    let ntfs = is_ntfs(root).unwrap_or(false);
    let tally = Tally { files: AtomicU64::new(0), bytes: AtomicU64::new(0), report: Mutex::new(()), on_progress };
    let pool = rayon::ThreadPoolBuilder::new()
        .stack_size(STACK)
        .build()
        .map_err(|e| io::Error::new(io::ErrorKind::Other, e))?;
    let tree = pool.install(|| collect(&walk_root, volume.cluster_size, &tally));
    tally.report();

    let root_name = root.file_name().unwrap_or(root.as_os_str()).to_string_lossy().into();
    let root_kind = if tree.failed { NodeKind::Denied } else { NodeKind::Dir };
    let mut nodes = vec![Node { name: root_name, parent: None, is_dir: root_kind == NodeKind::Dir, kind: root_kind, logical: 0, allocated: 0, modified: 0, children: vec![] }];
    let mut skipped = Vec::new();
    let mut seen_links = HashSet::new();
    // Single-threaded, name-sorted flatten: ids (and the hardlink winner) are deterministic,
    // and children always get larger ids than their parent.
    let mut stack = vec![(Scan::ROOT, root.to_path_buf(), tree)];
    while let Some((dir_id, dir_path, res)) = stack.pop() {
        if res.failed {
            skipped.push(dir_path);
            continue;
        }
        let mut dirs = Vec::new();
        for (e, sub) in res.entries.into_iter().zip(res.subs) {
            let id = nodes.len() as NodeId;
            let (mut logical, mut allocated) = (0, 0);
            let mut kind = if e.name_surrogate { NodeKind::Link } else { NodeKind::File };
            if let Some(sub) = sub {
                kind = if sub.failed { NodeKind::Denied } else { NodeKind::Dir };
                dirs.push((id, dir_path.join(&e.name), sub));
            } else if !e.is_dir && !e.name_surrogate && (!dedups(ntfs, e.file_id) || seen_links.insert(e.file_id)) {
                (logical, allocated) = (e.logical, e.allocated);
            }
            nodes.push(Node {
                name: e.name.to_string_lossy().into(),
                parent: Some(dir_id),
                is_dir: kind == NodeKind::Dir,
                kind,
                logical,
                allocated,
                modified: e.modified,
                children: vec![],
            });
            nodes[dir_id as usize].children.push(id);
        }
        // reversed so the name-first directory is processed first
        stack.extend(dirs.into_iter().rev());
    }

    // Children always have larger ids than their parent, so one reverse pass aggregates.
    for i in (1..nodes.len()).rev() {
        let p = nodes[i].parent.unwrap() as usize;
        let (l, a) = (nodes[i].logical, nodes[i].allocated);
        nodes[p].logical += l;
        nodes[p].allocated += a;
    }

    let is_volume_root = is_volume_root(root);
    let mft = if is_volume_root { volume_root(root).ok().as_deref().and_then(mft_size).unwrap_or(0) } else { 0 };
    Ok(Scan { nodes, skipped, volume, root_path: root.to_path_buf(), finished_at: SystemTime::now(), mft, is_volume_root })
}

#[cfg(test)]
mod tests {
    use super::{dedups, filetime_to_system, scan, wide};
    use std::path::Path;
    use std::time::{Duration, UNIX_EPOCH};

    #[test]
    fn wide_prefixes_only_drive_paths() {
        let w = |p: &str| String::from_utf16(wide(Path::new(p)).strip_suffix(&[0]).unwrap()).unwrap();
        assert_eq!(w(r"C:\a/b"), r"\\?\C:\a\b");
        for same in [r"\\?\C:\a", r"\\server\share\a", r"\\.\C:", r"a\b", r"C:a"] {
            assert_eq!(w(same), same);
        }
    }

    #[test]
    fn node_modified_matches_file_time() {
        let d = tempfile::tempdir().unwrap();
        std::fs::create_dir(d.path().join("sub")).unwrap();
        let f = std::fs::File::create(d.path().join("sub").join("a.txt")).unwrap();
        let want = UNIX_EPOCH + Duration::from_secs(1_700_000_000);
        f.set_modified(want).unwrap();
        drop(f);
        let s = scan(d.path(), &|_| {}).unwrap();
        let find = |n: &str| s.nodes.iter().find(|x| &*x.name == n).unwrap();
        let got = filetime_to_system(find("a.txt").modified).unwrap();
        assert_eq!(got.duration_since(UNIX_EPOCH).unwrap().as_secs(), 1_700_000_000);
        assert_ne!(find("sub").modified, 0);
        assert!(filetime_to_system(0).is_none());
    }

    #[test]
    fn dedup_only_for_trusted_ntfs_ids() {
        assert!(dedups(true, 42));
        assert!(!dedups(true, 0) && !dedups(true, u64::MAX));
        assert!(!dedups(false, 42));
    }
}

#[cfg(test)]
mod unexplained_tests {
    use super::*;

    fn fake(used: u64, scanned: u64, mft: u64) -> Scan {
        let root = Node { name: "".into(), parent: None, is_dir: true, kind: NodeKind::Dir, logical: 0, allocated: scanned, modified: 0, children: vec![] };
        Scan {
            nodes: vec![root],
            skipped: vec![],
            volume: VolumeInfo { total: used, free: 0, cluster_size: 4096 },
            root_path: PathBuf::from("C:\\"),
            finished_at: SystemTime::now(),
            mft,
            is_volume_root: true,
        }
    }

    #[test]
    fn unexplained_formula() {
        assert_eq!(fake(100, 70, 10).unexplained(), 20);
        assert_eq!(fake(100, 95, 10).unexplained(), 0);
    }

    #[test]
    fn system_item_by_path() {
        let node = |name: &str, parent: u32, children: Vec<u32>| Node { name: name.into(), parent: Some(parent), is_dir: true, kind: NodeKind::Dir, logical: 0, allocated: 0, modified: 0, children };
        let mut s = fake(100, 70, 10);
        s.nodes[0].children = vec![1, 2, 3];
        s.nodes.push(node("pagefile.sys", 0, vec![]));
        s.nodes.push(node("Windows", 0, vec![4]));
        s.nodes.push(node("Users", 0, vec![]));
        s.nodes.push(node("WinSxS", 2, vec![]));
        assert_eq!(s.system_item(1).unwrap().label, "페이징 파일");
        assert_eq!(s.system_item(4).unwrap().label, "구성 요소 저장소");
        assert!(s.system_item(3).is_none());
    }

    #[test]
    fn same_dir_ignores_prefix_case_and_separator() {
        assert!(same_dir(Path::new(r"\\?\C:\"), Path::new(r"c:\")));
        assert!(same_dir(Path::new(r"\\?\C:\"), Path::new("C:")));
        assert!(!same_dir(Path::new(r"\\?\C:\"), Path::new(r"D:\")));
    }
}
