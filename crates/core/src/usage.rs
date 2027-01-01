//! 사용 기록: 게임 바·시작 메뉴(UserAssist) 레지스트리 기록을 읽어 주인에 붙인다. Steam 기록은 주인에 이미 있다. 읽기 전용.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, REG_QWORD};

use crate::attribution::inventory::registry;
use crate::attribution::rules::{normalize_name, usage_cfg};
use crate::attribution::{strip_version, Attribution, Owner, OwnerId, OwnerKind};
use crate::scan::{filetime_to_system, Scan};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum UsageSource {
    Steam,
    GameBar,
    StartMenu,
}

impl UsageSource {
    /// 화면에 보이는 출처 이름.
    pub fn label(self) -> &'static str {
        match self {
            Self::Steam => "Steam",
            Self::GameBar => "게임 바",
            Self::StartMenu => "시작 메뉴",
        }
    }
}

#[derive(Clone, Debug)]
pub enum RawTarget {
    Exe(PathBuf),
    /// .lnk 파일 이름(확장자 제외)
    Shortcut(String),
}

#[derive(Clone, Debug)]
pub struct RawRecord {
    pub source: UsageSource,
    pub when: SystemTime,
    pub target: RawTarget,
}

#[derive(Clone, Debug)]
pub struct UsageRecord {
    pub source: UsageSource,
    pub when: SystemTime,
    pub why: String,
}

#[derive(Clone, Debug, Default)]
pub struct OwnerUsage {
    pub last: Option<(SystemTime, UsageSource)>,
    pub records: Vec<UsageRecord>,
    pub playtime_min: Option<u64>,
    pub steam_never: bool,
}

/// 1980년 이전·0은 잘못된 값으로 본다 (모든 출처 공통).
fn valid_time(ft: u64) -> Option<SystemTime> {
    const Y1980: u64 = 315_532_800; // unix seconds
    let t = filetime_to_system(ft)?;
    (t >= SystemTime::UNIX_EPOCH + Duration::from_secs(Y1980)).then_some(t)
}

fn rot13(s: &str) -> String {
    s.chars()
        .map(|c| match c {
            'a'..='z' => ((c as u8 - b'a' + 13) % 26 + b'a') as char,
            'A'..='Z' => ((c as u8 - b'A' + 13) % 26 + b'A') as char,
            _ => c,
        })
        .collect()
}

fn userassist_time(data: &[u8]) -> Option<SystemTime> {
    valid_time(u64::from_le_bytes(data.get(60..68)?.try_into().ok()?))
}

fn env(name: &str, default: &str) -> PathBuf {
    std::env::var_os(name).map(PathBuf::from).unwrap_or_else(|| PathBuf::from(default))
}

/// `{알려진 폴더 GUID}\나머지` 앞부분을 실제 폴더로 바꾼다. GUID가 없으면 그대로, 모르는 GUID면 None.
fn expand_known_folder(name: &str) -> Option<PathBuf> {
    let Some(rest) = name.strip_prefix('{') else { return Some(PathBuf::from(name)) };
    let (guid, rel) = rest.split_once("}\\")?;
    let appdata = || env("APPDATA", r"C:\Users\Default\AppData\Roaming");
    let windows = || env("SystemRoot", r"C:\Windows");
    let base = match guid.to_ascii_uppercase().as_str() {
        "6D809377-6AF0-444B-8957-A3773F02200E" => env("ProgramW6432", r"C:\Program Files"),
        "7C5A40EF-A0FB-4BFC-874A-C0F2E0B9FA8E" => env("ProgramFiles(x86)", r"C:\Program Files (x86)"),
        "F38BF404-1D43-42F2-9305-67DE0B28FC23" => windows(),
        "1AC14E77-02E7-4E5D-B744-2EB1AE5198B7" => windows().join("System32"),
        "D65231B0-B2F1-4857-A4CE-A8E7C6EA7D27" => windows().join("SysWOW64"),
        "F7F1ED05-9F6D-47A2-AAAE-29D317C6F066" => env("CommonProgramFiles", r"C:\Program Files\Common Files"),
        "0139D44E-6AFE-49F2-8690-3DAFCAE6FFB8" => {
            env("ProgramData", r"C:\ProgramData").join(r"Microsoft\Windows\Start Menu\Programs")
        }
        "A77F5D77-2E2B-44C3-A6A2-ABA601054A51" => appdata().join(r"Microsoft\Windows\Start Menu\Programs"),
        "9E3995AB-1F9C-4F13-B827-48B24B6C7174" => {
            appdata().join(r"Microsoft\Internet Explorer\Quick Launch\User Pinned")
        }
        _ => return None,
    };
    Some(base.join(rel))
}

/// 게임 바 + UserAssist. 읽지 못한 출처는 건너뛰고 경고만 남긴다.
pub fn read_records(warnings: &mut Vec<String>) -> Vec<RawRecord> {
    let mut out = Vec::new();
    read_game_bar(&mut out, warnings);
    read_user_assist(&mut out, warnings);
    out
}

fn read_game_bar(out: &mut Vec<RawRecord>, warnings: &mut Vec<String>) {
    let Some(root) = registry::open(HKEY_CURRENT_USER, r"System\GameConfigStore\Children", 0) else {
        warnings.push("게임 바 사용 기록을 읽지 못했습니다 (레지스트리 키 없음)".into());
        return;
    };
    for name in registry::subkeys(&root) {
        let Some(k) = registry::open(root.0, &name, 0) else { continue };
        let Some(path) = registry::string(&k, "MatchedExeFullPath") else { continue };
        let Some((REG_QWORD, b)) = registry::query(&k, "LastAccessed") else { continue };
        let Some(when) = b.get(..8).and_then(|b| valid_time(u64::from_le_bytes(b.try_into().ok()?))) else { continue };
        out.push(RawRecord { source: UsageSource::GameBar, when, target: RawTarget::Exe(PathBuf::from(path)) });
    }
}

fn read_user_assist(out: &mut Vec<RawRecord>, warnings: &mut Vec<String>) {
    const PATH: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\UserAssist";
    let Some(root) = registry::open(HKEY_CURRENT_USER, PATH, 0) else {
        warnings.push("시작 메뉴 사용 기록을 읽지 못했습니다 (레지스트리 키 없음)".into());
        return;
    };
    for guid in registry::subkeys(&root) {
        let Some(g) = registry::open(root.0, &guid, 0) else { continue };
        let Some(count) = registry::open(g.0, "Count", 0) else { continue };
        for raw_name in registry::values(&count) {
            let Some((_, data)) = registry::query(&count, &raw_name) else { continue };
            let Some(when) = userassist_time(&data) else { continue };
            let name = rot13(&raw_name);
            let lower = name.to_lowercase();
            let target = if lower.ends_with(".lnk") {
                let file = name.rsplit('\\').next().unwrap_or(&name);
                let Some(stem) = file.len().checked_sub(4).and_then(|n| file.get(..n)) else { continue };
                RawTarget::Shortcut(stem.to_string())
            } else if lower.ends_with(".exe") {
                match expand_known_folder(&name) {
                    Some(p) => RawTarget::Exe(p),
                    None => continue,
                }
            } else {
                continue;
            };
            out.push(RawRecord { source: UsageSource::StartMenu, when, target });
        }
    }
}

/// ④⑤·확인 불가 대상: 게임, 또는 설치 정보에서 찾은 프로그램(`app:`). 백그라운드 프로그램 제외 목록에 걸리면 제외.
pub fn eligible(owner: &Owner) -> bool {
    let kind_ok = match owner.kind {
        OwnerKind::Game => true,
        OwnerKind::Program => owner.key.starts_with("app:"),
        _ => false,
    };
    if !kind_ok {
        return false;
    }
    let n = normalize_name(&strip_version(&owner.name));
    let cfg = usage_cfg();
    !(cfg.exclude_contains.iter().any(|w| n.contains(w.as_str())) || cfg.exclude_exact.iter().any(|w| *w == n))
}

fn norm(p: &Path) -> String {
    p.to_string_lossy().to_lowercase().replace('/', "\\").trim_end_matches('\\').to_string()
}

pub fn attach(scan: &Scan, attr: &Attribution, raw: &[RawRecord], now: SystemTime) -> HashMap<OwnerId, OwnerUsage> {
    let owners: Vec<&Owner> = attr
        .owners
        .iter()
        .filter(|o| matches!(o.kind, OwnerKind::Game | OwnerKind::Program) && !o.key.starts_with("pub:"))
        .collect();
    let dirs: Vec<(String, OwnerId)> =
        owners.iter().flat_map(|o| o.locations.iter().map(|l| (norm(&scan.path_of(l.node)), o.id))).collect();
    let mut by_name: HashMap<String, Vec<OwnerId>> = HashMap::new();
    for o in &owners {
        let k = normalize_name(&strip_version(&o.name));
        if !k.is_empty() {
            by_name.entry(k).or_default().push(o.id);
        }
    }

    let mut recs: HashMap<OwnerId, Vec<UsageRecord>> = HashMap::new();
    for o in &owners {
        if let Some(when) = o.last_played {
            recs.entry(o.id).or_default().push(UsageRecord { source: UsageSource::Steam, when: when.min(now), why: "Steam 기록".into() });
        }
    }
    for r in raw {
        let (id, why) = match &r.target {
            RawTarget::Exe(p0) => {
                let p = norm(p0);
                let hit = dirs
                    .iter()
                    .filter(|(d, _)| p == *d || (p.starts_with(d.as_str()) && p.as_bytes().get(d.len()) == Some(&b'\\')))
                    .max_by_key(|(d, _)| d.len());
                match hit {
                    // 이미 지운 게임의 기록은 버린다 (감싸는 런처 주인에 붙지 않게). 주인 폴더에 맞은 기록만 stat — 끊긴 네트워크 드라이브에서 멈추지 않게.
                    Some((_, id)) if p0.exists() => (*id, "실행 파일 경로가 이 주인 폴더 안".to_string()),
                    _ => continue,
                }
            }
            RawTarget::Shortcut(file) => match by_name.get(&normalize_name(&strip_version(file))) {
                Some(ids) if ids.len() == 1 => (ids[0], format!("바로가기 이름 일치: {file}")),
                _ => continue,
            },
        };
        recs.entry(id).or_default().push(UsageRecord { source: r.source, when: r.when.min(now), why });
    }

    let mut out = HashMap::new();
    for o in owners {
        let mut records = recs.remove(&o.id).unwrap_or_default();
        records.sort_by(|a, b| b.when.cmp(&a.when));
        let steam_never =
            o.steam_appid.is_some() && o.last_played.is_none() && records.is_empty() && o.playtime_min.unwrap_or(0) == 0;
        if records.is_empty() && o.playtime_min.is_none() && !steam_never {
            continue;
        }
        let last = records.first().map(|r| (r.when, r.source));
        out.insert(o.id, OwnerUsage { last, records, playtime_min: o.playtime_min, steam_never });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rot13_roundtrip() {
        assert_eq!(rot13("HRZR_PGYFRFFVBA:P:\\Qbphzragf"), "UEME_CTLSESSION:C:\\Documents");
        let s = "{7C5A40EF}\\League of Legends.lnk 한글";
        assert_eq!(rot13(&rot13(s)), s);
    }

    fn ua(len: usize, ft: u64) -> Vec<u8> {
        let mut d = vec![0u8; len];
        if len >= 68 {
            d[60..68].copy_from_slice(&ft.to_le_bytes());
        }
        d
    }

    #[test]
    fn userassist_time_offset_60() {
        let ft = (11_644_473_600u64 + 1_700_000_000) * 10_000_000;
        let t = userassist_time(&ua(72, ft)).unwrap();
        assert_eq!(t, SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000));
    }

    #[test]
    fn bad_userassist_values_skipped() {
        let ok = (11_644_473_600u64 + 1_700_000_000) * 10_000_000;
        let y1975 = (11_644_473_600u64 + 160_000_000) * 10_000_000;
        assert!(userassist_time(&ua(67, ok)).is_none());
        assert!(userassist_time(&ua(68, 0)).is_none());
        assert!(userassist_time(&ua(68, y1975)).is_none());
    }

    #[test]
    fn expand_known_folder_program_files_x86() {
        let p = expand_known_folder(r"{7C5A40EF-A0FB-4BFC-874A-C0F2E0B9FA8E}\Foo\a.exe").unwrap();
        let s = p.to_string_lossy().to_lowercase();
        assert!(s.ends_with(r"program files (x86)\foo\a.exe"), "{s}");
        let s = expand_known_folder(r"{D65231B0-B2F1-4857-A4CE-A8E7C6EA7D27}\a.exe").unwrap().to_string_lossy().to_lowercase();
        assert!(s.ends_with(r"syswow64\a.exe"), "{s}");
        let s = expand_known_folder(r"{F7F1ED05-9F6D-47A2-AAAE-29D317C6F066}\a.exe").unwrap().to_string_lossy().to_lowercase();
        assert!(s.ends_with(r"\a.exe") && s.contains("common"), "{s}");
        assert!(expand_known_folder(r"{00000000-0000-0000-0000-000000000000}\a.exe").is_none());
        assert_eq!(expand_known_folder(r"D:\Games\a.exe").unwrap(), PathBuf::from(r"D:\Games\a.exe"));
    }
}
