use std::path::Path;

use crate::attribution::rules::system_items;

pub struct SystemItem {
    pub label: &'static str,
    pub note: &'static str,
}

/// Virtual row for the NTFS master file table; never appears in a directory listing.
pub const MFT_ITEM: SystemItem = SystemItem {
    label: "NTFS 파일 목록",
    note: "파일 수에 비례해 커짐. 줄일 수 없음",
};

/// `rel` is relative to the volume root; matched case-insensitively.
pub fn system_item_for(rel: &Path) -> Option<&'static SystemItem> {
    let key = rel
        .components()
        .map(|c| c.as_os_str().to_string_lossy().to_lowercase())
        .collect::<Vec<_>>()
        .join("\\");
    system_items().iter().find(|(k, _)| *k == key).map(|(_, v)| v)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn system_item_case_insensitive() {
        assert_eq!(system_item_for(Path::new(r"WINDOWS\winsxs")).unwrap().label, "구성 요소 저장소");
        assert_eq!(system_item_for(Path::new("pagefile.sys")).unwrap().label, "페이징 파일");
        assert!(system_item_for(Path::new("Users")).is_none());
    }

    #[test]
    fn all_v020_keys_resolve() {
        for k in [
            "pagefile.sys",
            "hiberfil.sys",
            "swapfile.sys",
            "System Volume Information",
            "$Recycle.Bin",
            r"Windows\SoftwareDistribution",
            r"Windows\WinSxS",
        ] {
            assert!(system_item_for(Path::new(k)).is_some(), "{k}");
        }
    }

    #[test]
    fn system_items_still_match() {
        assert_eq!(system_item_for(Path::new("$Recycle.Bin")).unwrap().label, "휴지통");
        assert_eq!(
            system_item_for(Path::new(r"Windows\SoftwareDistribution")).unwrap().label,
            "Windows 업데이트 캐시"
        );
        assert!(system_item_for(Path::new("Windows")).is_none());
    }
}
