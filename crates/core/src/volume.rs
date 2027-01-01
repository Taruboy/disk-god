use std::io;
use std::ffi::OsString;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};
use windows_sys::Win32::Storage::FileSystem::{
    GetDiskFreeSpaceExW, GetDiskFreeSpaceW, GetFileAttributesExW, GetFileExInfoStandard, GetVolumeInformationW,
    GetVolumePathNameW, WIN32_FILE_ATTRIBUTE_DATA,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VolumeInfo {
    pub total: u64,
    pub free: u64,
    pub cluster_size: u64,
}

impl VolumeInfo {
    pub fn used(&self) -> u64 {
        self.total.saturating_sub(self.free)
    }
}

fn wide(path: &Path) -> Vec<u16> {
    path.as_os_str().encode_wide().chain(Some(0)).collect()
}

/// Info for the volume containing `path`.
pub fn volume_info(path: &Path) -> io::Result<VolumeInfo> {
    let p = wide(path);
    let mut root = [0u16; 32768];
    // SAFETY: `p` is NUL-terminated; `root` length is passed in u16 units.
    if unsafe { GetVolumePathNameW(p.as_ptr(), root.as_mut_ptr(), root.len() as u32) } == 0 {
        return Err(io::Error::last_os_error());
    }

    let (mut _avail, mut total, mut free) = (0u64, 0u64, 0u64);
    // SAFETY: `root` is NUL-terminated by GetVolumePathNameW; out-pointers are valid.
    if unsafe { GetDiskFreeSpaceExW(root.as_ptr(), &mut _avail, &mut total, &mut free) } == 0 {
        return Err(io::Error::last_os_error());
    }

    let (mut spc, mut bps, mut _nfc, mut _tnc) = (0u32, 0u32, 0u32, 0u32);
    // SAFETY: same as above.
    if unsafe { GetDiskFreeSpaceW(root.as_ptr(), &mut spc, &mut bps, &mut _nfc, &mut _tnc) } == 0 {
        return Err(io::Error::last_os_error());
    }

    Ok(VolumeInfo { total, free, cluster_size: spc as u64 * bps as u64 })
}

/// Mount root of the volume containing `path`, e.g. `C:\`.
pub fn volume_root(path: &Path) -> io::Result<PathBuf> {
    let p = wide(path);
    let mut root = [0u16; 32768];
    // SAFETY: as in volume_info.
    if unsafe { GetVolumePathNameW(p.as_ptr(), root.as_mut_ptr(), root.len() as u32) } == 0 {
        return Err(io::Error::last_os_error());
    }
    let n = root.iter().position(|&c| c == 0).unwrap_or(root.len());
    Ok(PathBuf::from(OsString::from_wide(&root[..n])))
}

/// Size of the NTFS master file table; readable without admin rights. None on non-NTFS volumes.
pub fn mft_size(volume_root: &Path) -> Option<u64> {
    // metadata() opens a handle, which is denied without admin; GetFileAttributesExW does not.
    let p = wide(&volume_root.join("$MFT"));
    let mut d: WIN32_FILE_ATTRIBUTE_DATA = unsafe { std::mem::zeroed() };
    // SAFETY: p is NUL-terminated; d is a correctly sized out-buffer for GetFileExInfoStandard.
    let ok = unsafe { GetFileAttributesExW(p.as_ptr(), GetFileExInfoStandard, (&mut d as *mut WIN32_FILE_ATTRIBUTE_DATA).cast()) };
    (ok != 0).then(|| (d.nFileSizeHigh as u64) << 32 | d.nFileSizeLow as u64)
}

/// True if the volume containing `path` is NTFS (only there is FileId a reliable hardlink key).
pub fn is_ntfs(path: &Path) -> io::Result<bool> {
    let p = wide(path);
    let mut root = [0u16; 32768];
    // SAFETY: as in volume_info.
    if unsafe { GetVolumePathNameW(p.as_ptr(), root.as_mut_ptr(), root.len() as u32) } == 0 {
        return Err(io::Error::last_os_error());
    }
    let mut fs = [0u16; 64];
    // SAFETY: root is NUL-terminated; fs length is passed in u16 units; other out-params are optional.
    let ok = unsafe {
        GetVolumeInformationW(
            root.as_ptr(), std::ptr::null_mut(), 0, std::ptr::null_mut(),
            std::ptr::null_mut(), std::ptr::null_mut(), fs.as_mut_ptr(), fs.len() as u32,
        )
    };
    if ok == 0 {
        return Err(io::Error::last_os_error());
    }
    let n = fs.iter().position(|&c| c == 0).unwrap_or(fs.len());
    Ok(String::from_utf16_lossy(&fs[..n]).eq_ignore_ascii_case("NTFS"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn volume_info_of_temp_dir_is_sane() {
        let v = volume_info(&std::env::temp_dir()).unwrap();
        assert!(v.total > 0);
        assert!(v.free <= v.total);
        assert!(v.cluster_size >= 512 && v.cluster_size.is_power_of_two());
        assert_eq!(v.used(), v.total - v.free);
    }

    #[test]
    fn temp_dir_volume_is_ntfs() {
        // Assumes this machine's temp dir lives on an NTFS volume.
        assert!(is_ntfs(&std::env::temp_dir()).unwrap());
    }

    #[test]
    fn mft_size_readable_without_admin() {
        let root = volume_root(&std::env::temp_dir()).unwrap();
        let n = mft_size(&root).expect("$MFT size readable without admin");
        assert!(n > 1 << 20 && n < volume_info(&root).unwrap().used(), "mft = {n}");
    }

    #[test]
    fn used_saturates() {
        let v = VolumeInfo { total: 10, free: 20, cluster_size: 4096 };
        assert_eq!(v.used(), 0);
    }
}
