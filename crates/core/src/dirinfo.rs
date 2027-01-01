use std::ffi::OsString;
use std::io;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::Path;
use windows_sys::Win32::Foundation::{
    CloseHandle, GetLastError, ERROR_NO_MORE_FILES, HANDLE, INVALID_HANDLE_VALUE,
};
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, FileIdBothDirectoryInfo, GetFileInformationByHandleEx, FILE_ATTRIBUTE_DIRECTORY,
    FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_BACKUP_SEMANTICS, FILE_ID_BOTH_DIR_INFO,
    FILE_LIST_DIRECTORY, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
};

pub struct DirEntryInfo {
    pub name: OsString,
    pub is_dir: bool,          // FILE_ATTRIBUTE_DIRECTORY
    pub logical: u64,          // EndOfFile
    pub allocated: u64,        // AllocationSize
    pub file_id: u64,          // FileId
    pub modified: u64,         // LastWriteTime (FILETIME: 100ns since 1601)
    pub name_surrogate: bool,  // reparse point whose tag has the name-surrogate bit (junction, symlink)
    pub reparse_tag: Option<u32>, // Some(tag) when FILE_ATTRIBUTE_REPARSE_POINT is set
}

const NAME_SURROGATE: u32 = 0x2000_0000;
const BUF_BYTES: usize = 64 * 1024;

/// `dir` may be `\\?\`-prefixed. Err if the directory cannot be opened. "." and ".." are skipped.
pub fn read_dir_entries(dir: &Path) -> io::Result<Vec<DirEntryInfo>> {
    let w: Vec<u16> = dir.as_os_str().encode_wide().chain(std::iter::once(0)).collect();
    // SAFETY: w is NUL-terminated UTF-16.
    let h = unsafe {
        CreateFileW(
            w.as_ptr(),
            FILE_LIST_DIRECTORY,
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
            std::ptr::null(),
            OPEN_EXISTING,
            FILE_FLAG_BACKUP_SEMANTICS,
            std::ptr::null_mut(),
        )
    };
    if h == INVALID_HANDLE_VALUE {
        return Err(io::Error::last_os_error());
    }
    let r = enumerate(h);
    // SAFETY: h is a valid handle opened above; closed exactly once, whatever enumerate returned.
    unsafe { CloseHandle(h) };
    r
}

fn enumerate(h: HANDLE) -> io::Result<Vec<DirEntryInfo>> {
    let mut buf = vec![0u64; BUF_BYTES / 8]; // u64 backing => 8-byte aligned
    let name_off = std::mem::offset_of!(FILE_ID_BOTH_DIR_INFO, FileName);
    let mut out = Vec::new();
    loop {
        // SAFETY: buf is BUF_BYTES long and 8-byte aligned.
        let ok = unsafe {
            GetFileInformationByHandleEx(h, FileIdBothDirectoryInfo, buf.as_mut_ptr().cast(), BUF_BYTES as u32)
        };
        if ok == 0 {
            let e = unsafe { GetLastError() };
            if e == ERROR_NO_MORE_FILES {
                return Ok(out);
            }
            return Err(io::Error::from_raw_os_error(e as i32));
        }
        let base = buf.as_ptr().cast::<u8>();
        let mut off = 0usize;
        loop {
            // SAFETY: the kernel wrote well-formed, 8-byte-aligned records into buf; the header
            // must fit (checked) and the name bounds are checked before the name is read.
            if off + std::mem::size_of::<FILE_ID_BOTH_DIR_INFO>() > BUF_BYTES {
                return Err(io::Error::new(io::ErrorKind::InvalidData, "directory record overruns buffer"));
            }
            let e = unsafe { &*(base.add(off) as *const FILE_ID_BOTH_DIR_INFO) };
            let name_len = e.FileNameLength as usize; // bytes
            if off + name_off + name_len > BUF_BYTES {
                return Err(io::Error::new(io::ErrorKind::InvalidData, "directory record overruns buffer"));
            }
            let name_ptr = unsafe { base.add(off + name_off) } as *const u16;
            let units: Vec<u16> =
                (0..name_len / 2).map(|i| unsafe { name_ptr.add(i).read_unaligned() }).collect();
            let name = OsString::from_wide(&units);
            if name != "." && name != ".." {
                let reparse = e.FileAttributes & FILE_ATTRIBUTE_REPARSE_POINT != 0;
                out.push(DirEntryInfo {
                    name,
                    is_dir: e.FileAttributes & FILE_ATTRIBUTE_DIRECTORY != 0,
                    logical: e.EndOfFile as u64,
                    allocated: e.AllocationSize as u64,
                    file_id: e.FileId as u64,
                    modified: e.LastWriteTime as u64,
                    name_surrogate: reparse && (e.EaSize as u32 & NAME_SURROGATE) != 0,
                    reparse_tag: reparse.then_some(e.EaSize as u32),
                });
            }
            if e.NextEntryOffset == 0 {
                break;
            }
            off += e.NextEntryOffset as usize;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::volume::volume_info;
    use std::io::Write;
    use std::os::windows::fs::OpenOptionsExt;

    fn find<'a>(v: &'a [DirEntryInfo], n: &str) -> &'a DirEntryInfo {
        v.iter().find(|e| e.name == n).unwrap_or_else(|| panic!("{n} missing"))
    }

    #[test]
    fn file_sizes_match_std() {
        let d = tempfile::tempdir().unwrap();
        let c = volume_info(d.path()).unwrap().cluster_size;
        std::fs::write(d.path().join("a"), vec![1u8; 5000]).unwrap();
        let v = read_dir_entries(d.path()).unwrap();
        let e = find(&v, "a");
        assert_eq!(e.logical, 5000);
        assert!(e.allocated >= 5000 && e.allocated % c == 0);
        assert!(!e.is_dir && !e.name_surrogate);
    }

    #[test]
    fn dot_entries_excluded() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("a"), b"x").unwrap();
        let v = read_dir_entries(d.path()).unwrap();
        assert_eq!(v.len(), 1);
        assert!(v.iter().all(|e| e.name != "." && e.name != ".."));
    }

    #[test]
    fn hardlinks_share_file_id() {
        let d = tempfile::tempdir().unwrap();
        let (f, g) = (d.path().join("f"), d.path().join("g"));
        std::fs::write(&f, b"hello").unwrap();
        std::fs::hard_link(&f, &g).unwrap();
        let v = read_dir_entries(d.path()).unwrap();
        assert_eq!(find(&v, "f").file_id, find(&v, "g").file_id);
        assert_ne!(find(&v, "f").file_id, 0);
    }

    #[test]
    fn junction_is_name_surrogate() {
        let d = tempfile::tempdir().unwrap();
        let target = d.path().join("target");
        std::fs::create_dir(&target).unwrap();
        let j = d.path().join("j");
        let out = std::process::Command::new("cmd")
            .arg("/C").arg("mklink").arg("/J").arg(&j).arg(&target)
            .output().unwrap();
        assert!(out.status.success(), "mklink failed");
        let v = read_dir_entries(d.path()).unwrap();
        let (je, te) = (find(&v, "j"), find(&v, "target"));
        assert!(je.name_surrogate && je.is_dir);
        assert!(!te.name_surrogate && te.is_dir);
    }

    #[test]
    fn korean_and_long_names_listed() {
        let d = tempfile::tempdir().unwrap();
        let base = d.path().canonicalize().unwrap(); // already \\?\ form
        let mut p = base.join("사진");
        for _ in 0..4 {
            p.push("a".repeat(80));
        }
        assert!(p.as_os_str().len() > 300);
        std::fs::create_dir_all(&p).unwrap();
        std::fs::write(p.join("한글파일.txt"), b"x").unwrap();
        let v = read_dir_entries(&p).unwrap();
        assert_eq!(find(&v, "한글파일.txt").logical, 1);
        let v = read_dir_entries(p.parent().unwrap()).unwrap();
        assert_eq!(find(&v, &"a".repeat(80)).name, OsString::from("a".repeat(80)));
        let v = read_dir_entries(&base).unwrap();
        assert!(find(&v, "사진").is_dir);
    }

    #[test]
    fn large_dir_lists_all_entries() {
        let d = tempfile::tempdir().unwrap();
        for i in 0..3000 {
            std::fs::write(d.path().join(format!("file_with_a_longish_name_{i}.dat")), b"x").unwrap();
        }
        assert_eq!(read_dir_entries(d.path()).unwrap().len(), 3000);
    }

    #[test]
    fn locked_file_listed_with_size() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("l");
        let mut f = std::fs::OpenOptions::new().write(true).create(true).share_mode(0).open(&p).unwrap();
        f.write_all(&vec![7u8; 6000]).unwrap();
        f.sync_all().unwrap(); // NTFS directory-entry sizes lag for files open for write; flush so the listing is current
        let v = read_dir_entries(d.path()).unwrap();
        assert_eq!(find(&v, "l").logical, 6000);
    }

    #[test]
    fn missing_dir_is_err() {
        let d = tempfile::tempdir().unwrap();
        assert!(read_dir_entries(&d.path().join("nope")).is_err());
    }
}
