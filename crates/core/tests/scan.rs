use disk_god_core::scan::*;
use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

fn find(s: &Scan, name: &str) -> NodeId {
    s.nodes.iter().position(|n| &*n.name == name).unwrap_or_else(|| panic!("no node {name}")) as NodeId
}

fn no_progress() -> impl Fn(u64) + Sync {
    |_| {}
}

fn mklink_j(link: &std::path::Path, target: &std::path::Path) {
    let o = Command::new("cmd").args(["/C", "mklink", "/J"]).arg(link).arg(target).output().unwrap();
    assert!(o.status.success(), "mklink failed");
}

#[test]
fn dir_size_is_sum_of_children() {
    let d = tempfile::tempdir().unwrap();
    fs::create_dir_all(d.path().join("a/b")).unwrap();
    fs::write(d.path().join("a/1"), vec![0u8; 100]).unwrap();
    fs::write(d.path().join("a/b/2"), vec![0u8; 5000]).unwrap();
    let s = scan(d.path(), &no_progress()).unwrap();
    let a = &s.nodes[find(&s, "a") as usize];
    assert_eq!(a.logical, 5100);
    let sum: u64 = a.children.iter().map(|&c| s.nodes[c as usize].allocated).sum();
    assert_eq!(a.allocated, sum);
    assert!(a.allocated >= 5100);
    assert_eq!(s.scanned_allocated(), a.allocated);
}

#[test]
fn hardlink_counted_once() {
    let d = tempfile::tempdir().unwrap();
    let f = d.path().join("f");
    fs::write(&f, vec![1u8; 10000]).unwrap();
    fs::hard_link(&f, d.path().join("g")).unwrap();
    let s = scan(d.path(), &no_progress()).unwrap();
    assert_eq!(s.nodes[Scan::ROOT as usize].logical, 10000);
    assert_eq!(s.nodes[Scan::ROOT as usize].children.len(), 2);
}

#[test]
fn junction_not_followed() {
    let d = tempfile::tempdir().unwrap();
    fs::create_dir(d.path().join("real")).unwrap();
    fs::write(d.path().join("real/f"), vec![0u8; 5000]).unwrap();
    mklink_j(&d.path().join("j"), &d.path().join("real"));
    let s = scan(d.path(), &no_progress()).unwrap();
    assert_eq!(s.nodes[Scan::ROOT as usize].logical, 5000);
    let j = &s.nodes[find(&s, "j") as usize];
    assert!(j.children.is_empty());
    assert_eq!(j.logical, 0);
}

struct Restore(PathBuf);
impl Drop for Restore {
    fn drop(&mut self) {
        let user = std::env::var("USERNAME").unwrap();
        let _ = Command::new("icacls").arg(&self.0).arg("/remove:d").arg(user).output();
    }
}

#[test]
fn denied_dir_is_skipped_and_recorded() {
    let d = tempfile::tempdir().unwrap();
    let denied = d.path().join("d");
    fs::create_dir(&denied).unwrap();
    fs::write(denied.join("x"), vec![0u8; 3000]).unwrap();
    fs::write(d.path().join("sib"), vec![0u8; 2000]).unwrap();
    let user = std::env::var("USERNAME").unwrap();
    let _guard = Restore(denied.clone());
    let o = Command::new("icacls")
        .arg(&denied)
        .arg("/deny")
        .arg(format!("{user}:(OI)(CI)(RX)"))
        .output()
        .unwrap();
    assert!(o.status.success(), "icacls deny failed");
    let s = scan(d.path(), &no_progress()).unwrap();
    assert!(s.skipped.iter().any(|p| p == &denied), "skipped = {:?}", s.skipped);
    assert_eq!(s.nodes[Scan::ROOT as usize].logical, 2000);
}

#[test]
fn long_and_korean_paths_are_scanned() {
    let d = tempfile::tempdir().unwrap();
    let mut p = d.path().join("사진");
    for i in 0..7 {
        p.push(format!("{i}{}", "가".repeat(48)));
    }
    assert!(p.as_os_str().len() > 300);
    fs::create_dir_all(&p).unwrap();
    let leaf = p.join("leaf.bin");
    fs::write(&leaf, vec![0u8; 1000]).unwrap();
    let s = scan(d.path(), &no_progress()).unwrap();
    assert_eq!(s.nodes[Scan::ROOT as usize].logical, 1000);
    assert_eq!(s.path_of(find(&s, "leaf.bin")), leaf);
}

#[test]
fn onedrive_style_folder_is_traversed() {
    let d = tempfile::tempdir().unwrap();
    assert!(should_descend(&fs::symlink_metadata(d.path()).unwrap()));
    fs::write(d.path().join("f"), b"x").unwrap();
    assert!(!should_descend(&fs::symlink_metadata(d.path().join("f")).unwrap()));
    fs::create_dir(d.path().join("t")).unwrap();
    let j = d.path().join("j");
    mklink_j(&j, &d.path().join("t"));
    assert!(!should_descend(&fs::symlink_metadata(&j).unwrap()));
}

#[test]
fn children_by_size_is_descending() {
    let d = tempfile::tempdir().unwrap();
    for (n, sz) in [("s", 10usize), ("l", 100_000), ("m", 20_000)] {
        fs::write(d.path().join(n), vec![0u8; sz]).unwrap();
    }
    let s = scan(d.path(), &no_progress()).unwrap();
    let names: Vec<_> = s.children_by_size(Scan::ROOT).iter().map(|&c| s.nodes[c as usize].name.to_string()).collect();
    assert_eq!(names, ["l", "m", "s"]);
}

#[test]
fn progress_reports_file_count() {
    let d = tempfile::tempdir().unwrap();
    for n in ["a", "b", "c"] {
        fs::write(d.path().join(n), b"x").unwrap();
    }
    let last = AtomicU64::new(0);
    scan(d.path(), &|n| last.store(n, Ordering::Relaxed)).unwrap();
    assert_eq!(last.load(Ordering::Relaxed), 3);
}

#[test]
fn locked_file_counted_in_scan() {
    use std::io::Write;
    use std::os::windows::fs::OpenOptionsExt;
    let d = tempfile::tempdir().unwrap();
    let mut f = fs::OpenOptions::new().write(true).create(true).share_mode(0).open(d.path().join("l")).unwrap();
    f.write_all(&vec![7u8; 6000]).unwrap();
    f.sync_all().unwrap(); // needed: directory-entry sizes lag for open files (stale-size behaviour is covered by the .db test)
    let s = scan(d.path(), &no_progress()).unwrap();
    assert_eq!(s.nodes[Scan::ROOT as usize].logical, 6000);
}

#[test]
fn open_db_file_reports_current_size() {
    use std::io::Write;
    let d = tempfile::tempdir().unwrap();
    let mut f = fs::OpenOptions::new().write(true).create(true).open(d.path().join("x.DB")).unwrap();
    f.write_all(&[1u8; 4096]).unwrap();
    f.sync_all().unwrap();
    f.write_all(&vec![2u8; 1 << 20]).unwrap(); // grown while the handle stays open
    let s = scan(d.path(), &no_progress()).unwrap();
    assert_eq!(s.nodes[Scan::ROOT as usize].logical, 4096 + (1 << 20));
    drop(f);
}

#[test]
fn wof_compressed_file_has_real_allocation() {
    let d = tempfile::tempdir().unwrap();
    let p = d.path().join("w.txt");
    fs::write(&p, "compressible line of text
".repeat(41_000).into_bytes()[..1 << 20].to_vec()).unwrap();
    let o = Command::new("compact").args(["/c", "/exe:xpress4k"]).arg(&p).output().unwrap();
    assert!(o.status.success(), "compact failed: {}", String::from_utf8_lossy(&o.stdout));
    let s = scan(d.path(), &no_progress()).unwrap();
    let n = &s.nodes[find(&s, "w.txt") as usize];
    assert_eq!(n.logical, 1 << 20);
    assert!(n.allocated > 0 && n.allocated < 1 << 20, "allocated = {}", n.allocated);
    assert_eq!(n.allocated % s.volume.cluster_size, 0);
}

#[test]
fn hardlink_winner_is_deterministic() {
    let d = tempfile::tempdir().unwrap();
    fs::create_dir(d.path().join("a")).unwrap();
    fs::create_dir(d.path().join("b")).unwrap();
    fs::write(d.path().join("a/f"), vec![1u8; 10000]).unwrap();
    fs::hard_link(d.path().join("a/f"), d.path().join("b/g")).unwrap();
    let winner = |s: &Scan| {
        let id = s.nodes.iter().position(|n| !n.is_dir && n.logical == 10000).unwrap() as NodeId;
        s.path_of(id)
    };
    let first = winner(&scan(d.path(), &no_progress()).unwrap());
    for _ in 0..4 {
        assert_eq!(winner(&scan(d.path(), &no_progress()).unwrap()), first);
    }
}

#[test]
fn deep_tree_scans() {
    let d = tempfile::tempdir().unwrap();
    let mut p = d.path().to_path_buf();
    for _ in 0..200 {
        p.push("d");
    }
    fs::create_dir_all(&p).unwrap();
    fs::write(p.join("leaf"), vec![0u8; 1000]).unwrap();
    let s = scan(d.path(), &no_progress()).unwrap();
    assert_eq!(s.nodes[Scan::ROOT as usize].logical, 1000);
}

#[test]
fn mft_zero_for_non_root_scan() {
    let d = tempfile::tempdir().unwrap();
    let s = scan(d.path(), &no_progress()).unwrap();
    assert_eq!(s.mft, 0);
    assert!(!s.is_volume_root);
    assert_eq!(s.unexplained(), 0);
}

#[test]
fn junction_kind_is_link() {
    let d = tempfile::tempdir().unwrap();
    fs::create_dir(d.path().join("real")).unwrap();
    mklink_j(&d.path().join("j"), &d.path().join("real"));
    let s = scan(d.path(), &no_progress()).unwrap();
    let j = &s.nodes[find(&s, "j") as usize];
    assert_eq!(j.kind, NodeKind::Link);
    assert!(!j.is_dir);
}

#[test]
fn denied_dir_kind_is_denied() {
    let d = tempfile::tempdir().unwrap();
    let denied = d.path().join("d");
    fs::create_dir(&denied).unwrap();
    let user = std::env::var("USERNAME").unwrap();
    let _guard = Restore(denied.clone());
    let o = Command::new("icacls").arg(&denied).arg("/deny").arg(format!("{user}:(OI)(CI)(RX)")).output().unwrap();
    assert!(o.status.success(), "icacls deny failed");
    let s = scan(d.path(), &no_progress()).unwrap();
    assert_eq!(s.nodes[find(&s, "d") as usize].kind, NodeKind::Denied);
    assert!(s.skipped.iter().any(|p| p == &denied));
}

#[test]
fn file_and_dir_kinds() {
    let d = tempfile::tempdir().unwrap();
    fs::create_dir(d.path().join("sub")).unwrap();
    fs::write(d.path().join("f"), b"x").unwrap();
    let s = scan(d.path(), &no_progress()).unwrap();
    let (f, sub) = (&s.nodes[find(&s, "f") as usize], &s.nodes[find(&s, "sub") as usize]);
    assert_eq!((f.kind, f.is_dir), (NodeKind::File, false));
    assert_eq!((sub.kind, sub.is_dir), (NodeKind::Dir, true));
    assert_eq!(s.nodes[Scan::ROOT as usize].kind, NodeKind::Dir);
}

#[test]
fn progress_reports_bytes_up_to_the_total() {
    let d = tempfile::tempdir().unwrap();
    for i in 0..3000 {
        let sub = d.path().join(format!("d{}", i % 7));
        fs::create_dir_all(&sub).unwrap();
        fs::write(sub.join(format!("f{i}")), vec![0u8; 100 + i]).unwrap();
    }
    let seen = std::sync::Mutex::new(Vec::new());
    let s = scan_progress(d.path(), &|files, bytes| seen.lock().unwrap().push((files, bytes))).unwrap();
    let seen = seen.into_inner().unwrap();
    assert!(seen.len() >= 2, "throttled reports plus the final one");
    assert!(seen.windows(2).all(|w| w[0].0 <= w[1].0 && w[0].1 <= w[1].1), "monotonic: {seen:?}");
    // no hardlinks here, so the running sum ends exactly at the scanned total
    assert_eq!(*seen.last().unwrap(), (3000, s.scanned_allocated()));
}

#[test]
fn volume_root_detection() {
    let d = tempfile::tempdir().unwrap();
    assert!(!is_volume_root(d.path()));
    assert!(is_volume_root(std::path::Path::new("C:\\")));
}
