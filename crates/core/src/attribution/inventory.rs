//! 설치된 앱 목록 수집: Riot·Steam·Xbox 런처 정보와 Windows 설치 목록(레지스트리, 읽기 전용).

use std::collections::{HashMap, HashSet};
use std::path::{Component, Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AppKind {
    Game,
    Program,
}

#[derive(Clone, Debug)]
pub struct InstalledApp {
    pub name: String,
    pub publisher: Option<String>,
    pub kind: AppKind,
    pub source: &'static str,
    pub install_path: Option<PathBuf>,
    pub last_played: Option<SystemTime>,
    pub steam_appid: Option<u32>,
    pub playtime_min: Option<u64>,
    /// Registry `UninstallString` (raw) and the full registry key path it came from.
    pub uninstall: Option<String>,
    pub uninstall_key: Option<String>,
    /// Registry `DisplayVersion` (version matching of vendor product folders).
    pub version: Option<String>,
}

pub struct Inventory {
    pub apps: Vec<InstalledApp>,
    pub warnings: Vec<String>,
}

pub const SRC_RIOT: &str = "Riot 설치 정보";
pub(crate) const SRC_STEAM: &str = "Steam 설치 정보";
pub(crate) const SRC_XBOX: &str = "Xbox 게임 폴더";
pub(crate) const SRC_REG: &str = "Windows 설치 목록";
const STEAM_REDIST_APPID: &str = "228980";

pub fn collect_inventory(volume_root: &Path) -> Inventory {
    let mut inv = Inventory { apps: Vec::new(), warnings: Vec::new() };
    let pd = std::env::var_os("ProgramData").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(r"C:\ProgramData"));
    let riot = pd.join("Riot Games").join("Metadata");
    if riot.is_dir() {
        inv.apps.extend(riot_inner(&riot, &mut inv.warnings));
    }
    let steam = registry::steam_path()
        .map(|p| PathBuf::from(p.replace('/', "\\")))
        .filter(|p| p.is_dir())
        .or_else(|| Some(PathBuf::from(r"C:\Program Files (x86)\Steam")).filter(|p| p.is_dir()));
    if let Some(steam) = steam {
        inv.apps.extend(steam_inner(&steam, &mut inv.warnings));
    }
    let xbox = volume_root.join("XboxGames");
    if xbox.is_dir() {
        inv.apps.extend(xbox_apps(&xbox));
    }
    let reg = registry_apps();
    for a in inv.apps.iter_mut().filter(|a| a.source == SRC_RIOT) {
        (a.uninstall, a.uninstall_key) = uninstall_for(&a.name, &reg).unzip();
    }
    inv.apps.extend(reg);
    inv
}

/// Registry uninstall command + key of the entry whose DisplayName equals `name` (case-insensitive).
pub fn uninstall_for(name: &str, reg: &[InstalledApp]) -> Option<(String, String)> {
    let want = name.to_lowercase();
    reg.iter().find(|a| a.name.to_lowercase() == want).and_then(|a| Some((a.uninstall.clone()?, a.uninstall_key.clone()?)))
}

pub fn riot_apps(metadata_dir: &Path) -> Vec<InstalledApp> {
    riot_inner(metadata_dir, &mut Vec::new())
}

fn riot_inner(dir: &Path, warnings: &mut Vec<String>) -> Vec<InstalledApp> {
    let mut out = Vec::new();
    let Ok(rd) = std::fs::read_dir(dir) else {
        warnings.push(format!("Riot 설치 정보를 읽지 못했습니다: {}", dir.display()));
        return out;
    };
    for sub in rd.flatten().filter(|e| e.path().is_dir()) {
        let Ok(files) = std::fs::read_dir(sub.path()) else { continue };
        for f in files.flatten() {
            let p = f.path();
            if !p.to_string_lossy().ends_with(".product_settings.yaml") {
                continue;
            }
            let Ok(text) = std::fs::read_to_string(&p) else {
                warnings.push(format!("Riot 설정 파일을 읽지 못했습니다: {}", p.display()));
                continue;
            };
            // ponytail: yaml 파서 대신 한 줄만 읽는다. 다른 키가 필요해지면 파서 도입.
            let Some(raw) = text.lines().find_map(|l| l.strip_prefix("product_install_full_path:")) else {
                continue;
            };
            let Some(install) = existing_dir(raw) else { continue };
            out.push(InstalledApp {
                name: riot_name(&install),
                publisher: Some("Riot Games".into()),
                kind: AppKind::Game,
                source: SRC_RIOT,
                install_path: Some(install),
                last_played: None,
                steam_appid: None,
                playtime_min: None,
                uninstall: None,
                uninstall_key: None,
                version: None,
            });
        }
    }
    out
}

/// 따옴표·끝 구분자를 걷어낸 뒤 실제 폴더이면서 드라이브 루트가 아닌 경로만 돌려준다.
fn existing_dir(raw: &str) -> Option<PathBuf> {
    let p = PathBuf::from(raw.trim().trim_matches('"').trim_end_matches(['/', '\\']));
    let has_normal = p.components().any(|c| matches!(c, Component::Normal(_)));
    (has_normal && p.is_dir()).then_some(p)
}

fn riot_name(install: &Path) -> String {
    let comps: Vec<String> = install
        .components()
        .map(|c| c.as_os_str().to_string_lossy().into_owned())
        .collect();
    if let Some(i) = comps.iter().position(|c| c.eq_ignore_ascii_case("Riot Games")) {
        if let Some(n) = comps.get(i + 1) {
            return n.clone();
        }
    }
    comps
        .iter()
        .rev()
        .find(|c| !["live", "pbe"].contains(&c.to_ascii_lowercase().as_str()))
        .cloned()
        .unwrap_or_default()
}

pub fn steam_apps(steam_root: &Path) -> Vec<InstalledApp> {
    steam_inner(steam_root, &mut Vec::new())
}

fn steam_inner(root: &Path, warnings: &mut Vec<String>) -> Vec<InstalledApp> {
    let mut libs = vec![root.to_path_buf()];
    let vdf = root.join("steamapps").join("libraryfolders.vdf");
    if let Ok(text) = std::fs::read_to_string(&vdf) {
        match parse_vdf(&text).as_ref().and_then(|n| n.get("libraryfolders")) {
            Some(VdfNode::Map(entries)) => {
                for (_, v) in entries {
                    // 새 형식: "0" { "path" ... }, 옛 형식: "1" "D:\\path"
                    let p = match v {
                        VdfNode::Str(s) => Some(s.as_str()),
                        m => m.get("path").and_then(VdfNode::as_str),
                    };
                    if let Some(p) = p.filter(|p| Path::new(p).is_absolute()) {
                        libs.push(PathBuf::from(p));
                    }
                }
            }
            _ => warnings.push(format!("Steam 라이브러리 목록을 해석하지 못했습니다: {}", vdf.display())),
        }
    }
    let playtime = steam_playtime_inner(root, warnings);
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for lib in libs {
        if !seen.insert(lib.to_string_lossy().replace('/', "\\").to_lowercase()) {
            continue;
        }
        let steamapps = lib.join("steamapps");
        let Ok(rd) = std::fs::read_dir(&steamapps) else { continue };
        for f in rd.flatten() {
            let fname = f.file_name().to_string_lossy().into_owned();
            if !(fname.starts_with("appmanifest_") && fname.ends_with(".acf")) {
                continue;
            }
            let parsed = std::fs::read_to_string(f.path()).ok().and_then(|t| parse_vdf(&t));
            let Some(state) = parsed.as_ref().and_then(|n| n.get("AppState")) else {
                warnings.push(format!("Steam 앱 정보를 해석하지 못했습니다: {}", f.path().display()));
                continue;
            };
            let (Some(name), Some(dir)) = (
                state.get("name").and_then(VdfNode::as_str),
                state.get("installdir").and_then(VdfNode::as_str),
            ) else {
                continue;
            };
            if name.is_empty() || dir.is_empty() || !Path::new(dir).components().all(|c| matches!(c, Component::Normal(_))) {
                continue;
            }
            let install = steamapps.join("common").join(dir);
            if !install.is_dir() {
                continue;
            }
            let last_played = state
                .get("LastPlayed")
                .and_then(VdfNode::as_str)
                .and_then(|s| s.parse::<u64>().ok())
                .filter(|&s| s > 0)
                .map(|s| UNIX_EPOCH + Duration::from_secs(s));
            let appid_str = state.get("appid").and_then(VdfNode::as_str);
            let redist = appid_str == Some(STEAM_REDIST_APPID);
            let steam_appid = appid_str.and_then(|s| s.parse::<u32>().ok());
            out.push(InstalledApp {
                name: name.to_string(),
                publisher: None,
                kind: if redist { AppKind::Program } else { AppKind::Game },
                source: SRC_STEAM,
                install_path: Some(install),
                last_played,
                steam_appid,
                playtime_min: steam_appid.and_then(|id| playtime.get(&id).copied()),
                uninstall: None,
                uninstall_key: None,
                version: None,
            });
        }
    }
    out
}

/// 모든 Steam 계정의 앱별 누적 플레이 시간(분)을 더한다. 해석 못 한 파일은 건너뛴다.
pub fn steam_playtime(steam_root: &Path) -> HashMap<u32, u64> {
    steam_playtime_inner(steam_root, &mut Vec::new())
}

fn steam_playtime_inner(root: &Path, warnings: &mut Vec<String>) -> HashMap<u32, u64> {
    let mut out = HashMap::new();
    let Ok(rd) = std::fs::read_dir(root.join("userdata")) else { return out };
    for u in rd.flatten() {
        let f = u.path().join("config").join("localconfig.vdf");
        let text = match std::fs::read(&f) {
            Ok(b) => String::from_utf8_lossy(&b).into_owned(),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(_) => {
                warnings.push(format!("Steam 플레이 시간을 읽지 못했습니다: {}", f.display()));
                continue;
            }
        };
        let Some(tree) = parse_vdf(&text) else {
            warnings.push(format!("Steam 플레이 시간을 해석하지 못했습니다: {}", f.display()));
            continue;
        };
        let apps = ["UserLocalConfigStore", "Software", "Valve", "Steam", "apps"]
            .iter()
            .try_fold(&tree, |n, k| n.get(k));
        let Some(VdfNode::Map(apps)) = apps else { continue };
        for (id, app) in apps {
            let min = app.get("Playtime").and_then(VdfNode::as_str).and_then(|s| s.parse::<u64>().ok());
            if let (Ok(id), Some(min)) = (id.parse::<u32>(), min) {
                *out.entry(id).or_default() += min;
            }
        }
    }
    out
}

pub fn xbox_apps(xbox_root: &Path) -> Vec<InstalledApp> {
    let Ok(rd) = std::fs::read_dir(xbox_root) else { return Vec::new() };
    rd.flatten()
        .filter(|e| e.path().is_dir())
        .filter(|e| !e.file_name().to_string_lossy().eq_ignore_ascii_case("GameSave"))
        .map(|e| InstalledApp {
            name: e.file_name().to_string_lossy().into_owned(),
            publisher: None,
            kind: AppKind::Game,
            source: SRC_XBOX,
            install_path: Some(e.path()),
            last_played: None,
            steam_appid: None,
            playtime_min: None,
            uninstall: None,
            uninstall_key: None,
            version: None,
        })
        .collect()
}

pub fn registry_apps() -> Vec<InstalledApp> {
    let mut seen = HashSet::new();
    registry::uninstall_entries()
        .into_iter()
        .filter(|a| seen.insert((a.name.to_lowercase(), a.install_path.clone())))
        .collect()
}

/// The running Windows build from the registry (no version-lie shims); None when unreadable.
pub fn windows_build() -> Option<String> {
    registry::windows_build()
}

pub(crate) mod registry {
    use super::*;
    use windows_sys::Win32::Foundation::{ERROR_MORE_DATA, ERROR_SUCCESS};
    use windows_sys::Win32::System::Registry::*;

    pub(crate) struct Key(pub(crate) HKEY);
    impl Drop for Key {
        fn drop(&mut self) {
            unsafe { RegCloseKey(self.0) };
        }
    }

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(Some(0)).collect()
    }

    pub(crate) fn open(parent: HKEY, sub: &str, extra: u32) -> Option<Key> {
        let mut h: HKEY = std::ptr::null_mut();
        let rc = unsafe { RegOpenKeyExW(parent, wide(sub).as_ptr(), 0, KEY_READ | extra, &mut h) };
        (rc == ERROR_SUCCESS).then_some(Key(h))
    }

    pub(crate) fn query(key: &Key, name: &str) -> Option<(u32, Vec<u8>)> {
        let n = wide(name);
        let mut ty = 0u32;
        let mut len = 0u32;
        let rc = unsafe {
            RegQueryValueExW(key.0, n.as_ptr(), std::ptr::null(), &mut ty, std::ptr::null_mut(), &mut len)
        };
        if rc != ERROR_SUCCESS || len > 1 << 20 {
            return None;
        }
        let mut buf = vec![0u8; len as usize + 2];
        let mut len2 = len;
        let rc = unsafe {
            RegQueryValueExW(key.0, n.as_ptr(), std::ptr::null(), &mut ty, buf.as_mut_ptr(), &mut len2)
        };
        if rc != ERROR_SUCCESS || len2 > len {
            return None;
        }
        buf.truncate(len2 as usize);
        Some((ty, buf))
    }

    pub(crate) fn string(key: &Key, name: &str) -> Option<String> {
        let (ty, buf) = query(key, name)?;
        if (ty != REG_SZ && ty != REG_EXPAND_SZ) || buf.len() % 2 != 0 {
            return None;
        }
        let u: Vec<u16> = buf.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
        let end = u.iter().position(|&c| c == 0).unwrap_or(u.len());
        let s = String::from_utf16_lossy(&u[..end]).trim().to_string();
        (!s.is_empty()).then_some(s)
    }

    fn dword(key: &Key, name: &str) -> Option<u32> {
        let (ty, buf) = query(key, name)?;
        (ty == REG_DWORD && buf.len() == 4).then(|| u32::from_le_bytes([buf[0], buf[1], buf[2], buf[3]]))
    }

    pub(crate) fn values(key: &Key) -> Vec<String> {
        let mut out = Vec::new();
        for i in 0.. {
            let mut buf = [0u16; 2048];
            let mut len = buf.len() as u32;
            let rc = unsafe {
                RegEnumValueW(key.0, i, buf.as_mut_ptr(), &mut len, std::ptr::null(), std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut())
            };
            match rc {
                ERROR_SUCCESS => out.push(String::from_utf16_lossy(&buf[..len as usize])),
                ERROR_MORE_DATA => {}
                _ => break,
            }
        }
        out
    }

    pub fn steam_path() -> Option<String> {
        string(&open(HKEY_CURRENT_USER, r"Software\Valve\Steam", 0)?, "SteamPath")
    }

    /// `CurrentBuild.UBR` (e.g. `26100.2605`), or just `CurrentBuild` when UBR is missing.
    pub fn windows_build() -> Option<String> {
        let k = open(HKEY_LOCAL_MACHINE, r"SOFTWARE\Microsoft\Windows NT\CurrentVersion", 0)?;
        let build = string(&k, "CurrentBuild")?;
        Some(match dword(&k, "UBR") { Some(u) => format!("{build}.{u}"), None => build })
    }

    pub(crate) fn subkeys(key: &Key) -> Vec<String> {
        let mut out = Vec::new();
        for i in 0.. {
            let mut buf = [0u16; 256];
            let mut len = buf.len() as u32;
            let rc = unsafe {
                RegEnumKeyExW(
                    key.0,
                    i,
                    buf.as_mut_ptr(),
                    &mut len,
                    std::ptr::null(),
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                )
            };
            match rc {
                ERROR_SUCCESS => out.push(String::from_utf16_lossy(&buf[..len as usize])),
                ERROR_MORE_DATA => {}
                _ => break,
            }
        }
        out
    }

    pub fn uninstall_entries() -> Vec<InstalledApp> {
        const PATH: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall";
        let views = [
            (HKEY_LOCAL_MACHINE, KEY_WOW64_64KEY),
            (HKEY_LOCAL_MACHINE, KEY_WOW64_32KEY),
            (HKEY_CURRENT_USER, 0),
        ];
        let mut out = Vec::new();
        for (hive, flag) in views {
            let Some(root) = open(hive, PATH, flag) else { continue };
            for name in subkeys(&root) {
                let Some(k) = open(root.0, &name, flag) else { continue };
                if dword(&k, "SystemComponent") == Some(1) || string(&k, "ParentKeyName").is_some() {
                    continue;
                }
                let Some(display) = string(&k, "DisplayName") else { continue };
                let install_path = string(&k, "InstallLocation").and_then(|s| existing_dir(&s));
                out.push(InstalledApp {
                    name: display,
                    publisher: string(&k, "Publisher"),
                    kind: AppKind::Program,
                    source: SRC_REG,
                    install_path,
                    last_played: None,
                    steam_appid: None,
                    playtime_min: None,
                    uninstall: string(&k, "UninstallString"),
                    uninstall_key: Some(format!(r"{}\{name}", full_path(hive, flag))),
                    version: string(&k, "DisplayVersion"),
                });
            }
        }
        out
    }

    /// Full registry path of the Uninstall key in the given hive/view (the 32-bit view shows up as WOW6432Node).
    fn full_path(hive: HKEY, flag: u32) -> &'static str {
        match (hive == HKEY_CURRENT_USER, flag == KEY_WOW64_32KEY) {
            (true, _) => r"HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall",
            (false, true) => r"HKLM\Software\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall",
            _ => r"HKLM\Software\Microsoft\Windows\CurrentVersion\Uninstall",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum VdfNode {
    Str(String),
    Map(Vec<(String, VdfNode)>),
}

impl VdfNode {
    pub fn get(&self, key: &str) -> Option<&VdfNode> {
        match self {
            VdfNode::Map(v) => v.iter().find(|(k, _)| k.eq_ignore_ascii_case(key)).map(|(_, n)| n),
            _ => None,
        }
    }
    pub fn as_str(&self) -> Option<&str> {
        match self {
            VdfNode::Str(s) => Some(s),
            _ => None,
        }
    }
}

enum Tok {
    Str(String),
    Open,
    Close,
}

fn vdf_tokens(text: &str) -> Option<Vec<Tok>> {
    let mut toks = Vec::new();
    let mut it = text.chars().peekable();
    while let Some(c) = it.next() {
        match c {
            '{' => toks.push(Tok::Open),
            '}' => toks.push(Tok::Close),
            '"' => {
                let mut s = String::new();
                loop {
                    match it.next()? {
                        '"' => break,
                        '\\' => s.push(match it.next()? {
                            'n' => '\n',
                            't' => '\t',
                            o => o, // \\ → \, \" → "
                        }),
                        o => s.push(o),
                    }
                }
                toks.push(Tok::Str(s));
            }
            '/' if it.peek() == Some(&'/') => {
                for o in it.by_ref() {
                    if o == '\n' {
                        break;
                    }
                }
            }
            c if c.is_whitespace() => {}
            _ => return None,
        }
    }
    Some(toks)
}

fn vdf_map(toks: &mut std::vec::IntoIter<Tok>, depth: u8) -> Option<Vec<(String, VdfNode)>> {
    let top = depth == 0;
    if depth > 32 {
        return None;
    }
    let mut out = Vec::new();
    loop {
        match toks.next() {
            None => return top.then_some(out),
            Some(Tok::Close) => return (!top).then_some(out),
            Some(Tok::Open) => return None,
            Some(Tok::Str(k)) => match toks.next()? {
                Tok::Str(v) => out.push((k, VdfNode::Str(v))),
                Tok::Open => out.push((k, VdfNode::Map(vdf_map(toks, depth + 1)?))),
                Tok::Close => return None,
            },
        }
    }
}

pub fn parse_vdf(text: &str) -> Option<VdfNode> {
    let toks = vdf_tokens(text)?;
    Some(VdfNode::Map(vdf_map(&mut toks.into_iter(), 0)?))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn fwd(p: &Path) -> String {
        p.to_string_lossy().replace('\\', "/")
    }

    #[test]
    fn riot_parses_install_path() {
        let t = tempfile::tempdir().unwrap();
        let game = t.path().join("Riot Games/VALORANT/live");
        fs::create_dir_all(&game).unwrap();
        let meta = t.path().join("meta/valorant.live");
        fs::create_dir_all(&meta).unwrap();
        fs::write(
            meta.join("valorant.live.product_settings.yaml"),
            format!("product_install_full_path: \"{}\"\nproduct_install_root: \"x\"\n", fwd(&game)),
        )
        .unwrap();
        let apps = riot_apps(&t.path().join("meta"));
        assert_eq!(apps.len(), 1);
        assert_eq!(apps[0].name, "VALORANT");
        assert_eq!(apps[0].kind, AppKind::Game);
        assert_eq!(apps[0].publisher.as_deref(), Some("Riot Games"));
        assert_eq!(apps[0].install_path.as_deref(), Some(game.as_path()));
    }

    #[test]
    fn missing_install_path_is_ignored() {
        let t = tempfile::tempdir().unwrap();
        let meta = t.path().join("meta/x.pbe");
        fs::create_dir_all(&meta).unwrap();
        fs::write(
            meta.join("x.pbe.product_settings.yaml"),
            format!("product_install_full_path: \"{}/Riot Games/X/PBE\"\n", fwd(t.path())),
        )
        .unwrap();
        assert!(riot_apps(&t.path().join("meta")).is_empty());
    }

    #[test]
    fn steam_parses_library_and_manifest() {
        let t = tempfile::tempdir().unwrap();
        let sa = t.path().join("steamapps");
        fs::create_dir_all(sa.join("common/Goose Goose Duck")).unwrap();
        fs::create_dir_all(sa.join("common/Steamworks Shared")).unwrap();
        let esc = t.path().to_string_lossy().replace('\\', "\\\\");
        fs::write(
            sa.join("libraryfolders.vdf"),
            format!("\"libraryfolders\"\n{{\n\t\"0\"\n\t{{\n\t\t\"path\"\t\t\"{esc}\"\n\t}}\n}}\n"),
        )
        .unwrap();
        fs::write(
            sa.join("appmanifest_1568590.acf"),
            "\"AppState\"\n{\n\t\"appid\"\t\"1568590\"\n\t\"name\"\t\"Goose Goose Duck\"\n\t\"installdir\"\t\"Goose Goose Duck\"\n\t\"LastPlayed\"\t\"1790432609\"\n}\n",
        )
        .unwrap();
        fs::write(
            sa.join("appmanifest_228980.acf"),
            "\"AppState\"\n{\n\t\"appid\"\t\"228980\"\n\t\"name\"\t\"Steamworks Common Redistributables\"\n\t\"installdir\"\t\"Steamworks Shared\"\n\t\"LastPlayed\"\t\"0\"\n}\n",
        )
        .unwrap();
        let mut apps = steam_apps(t.path());
        apps.sort_by(|a, b| a.name.cmp(&b.name));
        assert_eq!(apps.len(), 2);
        assert_eq!(apps[0].name, "Goose Goose Duck");
        assert_eq!(apps[0].kind, AppKind::Game);
        assert!(apps[0].last_played.is_some());
        assert_eq!(apps[0].install_path.as_deref(), Some(sa.join("common/Goose Goose Duck").as_path()));
        assert_eq!(apps[1].kind, AppKind::Program);
        assert!(apps[1].last_played.is_none());
    }

    fn lc(root: &Path, user: &str, key: &str, id: &str, mins: u64) {
        let d = root.join("userdata").join(user).join("config");
        fs::create_dir_all(&d).unwrap();
        fs::write(
            d.join("localconfig.vdf"),
            format!("\"UserLocalConfigStore\"\n{{\n\t\"Software\"\n\t{{\n\t\t\"Valve\"\n\t\t{{\n\t\t\t\"Steam\"\n\t\t\t{{\n\t\t\t\t\"apps\"\n\t\t\t\t{{\n\t\t\t\t\t\"{id}\"\n\t\t\t\t\t{{\n\t\t\t\t\t\t\"{key}\"\t\t\"{mins}\"\n\t\t\t\t\t}}\n\t\t\t\t}}\n\t\t\t}}\n\t\t}}\n\t}}\n}}\n"),
        )
        .unwrap();
    }

    #[test]
    fn playtime_sums_accounts() {
        let t = tempfile::tempdir().unwrap();
        lc(t.path(), "1", "Playtime", "289070", 378);
        lc(t.path(), "2", "playtime", "289070", 895);
        fs::create_dir_all(t.path().join("userdata/3/config")).unwrap();
        fs::write(t.path().join("userdata/3/config/localconfig.vdf"), "\"a\" {").unwrap();
        let mut w = Vec::new();
        let m = steam_playtime_inner(t.path(), &mut w);
        assert_eq!(w.len(), 1, "{w:?}");
        assert_eq!(m.len(), 1);
        assert_eq!(m[&289070], 1273);
    }

    #[test]
    fn unreadable_localconfig_warns() {
        let t = tempfile::tempdir().unwrap();
        // a directory named localconfig.vdf: exists but read fails with a non-NotFound error
        fs::create_dir_all(t.path().join("userdata/1/config/localconfig.vdf")).unwrap();
        let mut w = Vec::new();
        assert!(steam_playtime_inner(t.path(), &mut w).is_empty());
        assert_eq!(w.len(), 1, "{w:?}");
    }

    #[test]
    fn steam_app_carries_appid_and_playtime() {
        let t = tempfile::tempdir().unwrap();
        let sa = t.path().join("steamapps");
        fs::create_dir_all(sa.join("common/Goose Goose Duck")).unwrap();
        fs::write(
            sa.join("appmanifest_1568590.acf"),
            "\"AppState\"\n{\n\t\"appid\"\t\"1568590\"\n\t\"name\"\t\"Goose Goose Duck\"\n\t\"installdir\"\t\"Goose Goose Duck\"\n}\n",
        )
        .unwrap();
        lc(t.path(), "1", "Playtime", "1568590", 42);
        let apps = steam_apps(t.path());
        assert_eq!(apps[0].steam_appid, Some(1568590));
        assert_eq!(apps[0].playtime_min, Some(42));
    }

    #[test]
    fn malformed_manifests_are_skipped() {
        let t = tempfile::tempdir().unwrap();
        let sa = t.path().join("steamapps");
        fs::create_dir_all(&sa).unwrap();
        fs::write(sa.join("libraryfolders.vdf"), "\"libraryfolders\" { \"0\" {").unwrap();
        fs::write(sa.join("appmanifest_1.acf"), "\"AppState\" { \"name\" ").unwrap();
        fs::write(sa.join("appmanifest_2.acf"), "garbage \u{0}{{{").unwrap();
        fs::create_dir_all(sa.join("common/Good")).unwrap();
        fs::write(
            sa.join("appmanifest_3.acf"),
            "\"AppState\"
{
	\"appid\"	\"3\"
	\"name\"	\"Good\"
	\"installdir\"	\"Good\"
}
",
        )
        .unwrap();
        let apps = steam_apps(t.path());
        assert_eq!(apps.len(), 1);
        assert_eq!(apps[0].name, "Good");
        let meta = t.path().join("meta/a");
        fs::create_dir_all(&meta).unwrap();
        fs::write(meta.join("a.product_settings.yaml"), "::: [broken\n\u{0}").unwrap();
        assert!(riot_apps(&t.path().join("meta")).is_empty());
        assert!(parse_vdf("\"a\" {").is_none());
        assert!(parse_vdf("}").is_none());
    }

    #[test]
    fn xbox_folders_become_games() {
        let t = tempfile::tempdir().unwrap();
        fs::create_dir_all(t.path().join("GameSave")).unwrap();
        fs::create_dir_all(t.path().join("Minecraft Launcher")).unwrap();
        let apps = xbox_apps(t.path());
        assert_eq!(apps.len(), 1);
        assert_eq!(apps[0].name, "Minecraft Launcher");
        assert_eq!(apps[0].kind, AppKind::Game);
    }

    #[test]
    fn riot_uninstall_from_registry_by_name() {
        let reg = |n: &str, u: &str, k: &str| InstalledApp {
            name: n.into(),
            publisher: None,
            kind: AppKind::Program,
            source: SRC_REG,
            install_path: None,
            last_played: None,
            steam_appid: None,
            playtime_min: None,
            uninstall: Some(u.into()),
            uninstall_key: Some(k.into()),
            version: None,
        };
        let regs = vec![reg("Other", "o.exe", r"HKCU\o"), reg("VALORANT", "v.exe /S", r"HKCU\Uninstall\Riot Game valorant.live")];
        assert_eq!(uninstall_for("valorant", &regs), Some(("v.exe /S".into(), r"HKCU\Uninstall\Riot Game valorant.live".into())));
        assert_eq!(uninstall_for("Nope", &regs), None);
    }

    #[test]
    fn registry_apps_returns() {
        for a in registry_apps() {
            assert!(!a.name.is_empty());
            if let Some(p) = &a.install_path {
                assert!(p.exists(), "{}", p.display());
            }
        }
    }

    #[test]
    fn windows_build_is_numeric() {
        let b = windows_build().expect("CurrentBuild");
        assert!(b.split('.').all(|p| !p.is_empty() && p.bytes().all(|c| c.is_ascii_digit())), "{b}");
    }

    #[test]
    fn vdf_nested_parse() {
        let n = parse_vdf("\"libraryfolders\" { \"0\" { \"path\" \"C:\\\\Steam\" } }").unwrap();
        let p = n.get("libraryfolders").and_then(|n| n.get("0")).and_then(|n| n.get("path"));
        assert_eq!(p.and_then(VdfNode::as_str), Some("C:\\Steam"));
    }

    #[test]
    fn root_and_escaping_install_paths_are_rejected() {
        let cwd = std::env::current_dir().unwrap();
        let root = cwd.ancestors().last().unwrap().to_string_lossy().into_owned();
        assert!(existing_dir(&root).is_none());
        assert!(existing_dir(&format!("\"{root}\"")).is_none());
        assert!(existing_dir(&root.replace('\\', "/")).is_none());
        assert!(existing_dir("").is_none());
        assert!(existing_dir(&fwd(&cwd)).is_some());

        let t = tempfile::tempdir().unwrap();
        let sa = t.path().join("steamapps");
        fs::create_dir_all(sa.join("common/Real")).unwrap();
        fs::create_dir_all(t.path().join("outside")).unwrap();
        let abs = fwd(&t.path().join("outside"));
        for (i, dir) in ["", "..", "../../outside", abs.as_str()].iter().enumerate() {
            fs::write(
                sa.join(format!("appmanifest_{i}.acf")),
                format!("\"AppState\" {{ \"name\" \"Bad\" \"installdir\" \"{dir}\" }}"),
            )
            .unwrap();
        }
        fs::write(
            sa.join("appmanifest_9.acf"),
            "\"AppState\" { \"name\" \"Real\" \"installdir\" \"Real\" }",
        )
        .unwrap();
        let apps = steam_apps(t.path());
        assert_eq!(apps.len(), 1);
        assert_eq!(apps[0].name, "Real");
    }

    #[test]
    fn steam_library_dedup_ignores_case_and_separators() {
        let t = tempfile::tempdir().unwrap();
        let sa = t.path().join("steamapps");
        fs::create_dir_all(sa.join("common/Dup")).unwrap();
        let alias = fwd(t.path()).to_uppercase();
        fs::write(
            sa.join("libraryfolders.vdf"),
            format!("\"libraryfolders\" {{ \"0\" {{ \"path\" \"{alias}\" }} }}"),
        )
        .unwrap();
        fs::write(
            sa.join("appmanifest_5.acf"),
            "\"AppState\" { \"name\" \"Dup\" \"installdir\" \"Dup\" }",
        )
        .unwrap();
        assert_eq!(steam_apps(t.path()).len(), 1);
    }
}
