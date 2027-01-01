//! 스캔 결과를 주인(게임·프로그램·개발 캐시·시스템·사용자 파일·연결되지 않은 앱 데이터)별로 묶는다.
//! 하향 순회 한 번으로 "현재 주인"을 물려주고, 용량은 파일(잎) 기준으로 한 번만 더한다.

pub mod inventory;
pub mod rules;
mod unclassified;
pub use unclassified::*;

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use crate::scan::{NodeId, NodeKind, Scan};
use crate::system::SystemItem;
use inventory::{AppKind, InstalledApp, Inventory, SRC_REG};
use rules::{
    dev_cache_for, dev_marker_for, disposition_for, is_alias_vendor, is_database_log, is_db_marker, is_dev_cache_name, is_shared_name, is_stopword, is_virtual_disk,
    known_dev_cache_path, normalize_name, owner_product, system_items, vendor_product, Disposition,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum OwnerKind {
    Game,
    Program,
    DevCache,
    System,
    UserFiles,
    Unlinked,
}

pub type OwnerId = u32;

#[derive(Clone, Debug)]
pub struct Location {
    pub node: NodeId,
    pub bytes: u64,
    pub removable: u64,
    pub user_data: u64,
    /// 가상 디스크(.vhdx 등) bytes; counted in `bytes` but never in `removable`
    /// (also inside a whole-folder dev cache, since v0.7.0).
    pub virtual_disk: u64,
    pub removable_reasons: Vec<(&'static str, u64)>,
    /// Topmost nodes where the "removable" judgement starts (a folder or a file); never under
    /// another root, never inside user data, never a virtual-disk file. Empty for dev caches.
    pub removable_roots: Vec<NodeId>,
    /// Same rule as `removable_roots`, for the user-data judgement (settings, saves).
    pub user_data_roots: Vec<NodeId>,
    pub in_install_dir: bool,
    pub evidence: String,
    /// Linked by company folder (LocalLow game, Roaming vendor product): the whole folder is the backup root.
    pub backup_whole: bool,
}

#[derive(Clone, Debug)]
pub struct Owner {
    pub id: OwnerId,
    pub kind: OwnerKind,
    pub name: String,
    pub evidence: String,
    pub bytes: u64,
    pub removable: u64,
    pub user_data: u64,
    pub last_played: Option<SystemTime>,
    /// 게임·프로그램 주인의 설치 출처(`SRC_*`).
    pub app_source: Option<&'static str>,
    pub steam_appid: Option<u32>,
    pub playtime_min: Option<u64>,
    /// Registry uninstall command and its full key path (app-based owners only).
    pub uninstall: Option<String>,
    pub uninstall_key: Option<String>,
    pub locations: Vec<Location>,
    /// Unlinked only: the top folder's name is one many programs share (R21), so no owner can be told apart.
    pub shared_name: bool,
    /// Stable across rescans and inventory changes (for remembered user choices).
    pub key: String,
    /// Dev caches grouped under a project root (R12) only.
    pub dev_project: Option<NodeId>,
    pub dev_tool: Option<&'static str>,
}

#[derive(Clone, Debug)]
pub struct Attribution {
    pub owners: Vec<Owner>,
    pub unclassified: u64,
    pub unlinked: u64,
    /// What makes up `unclassified`; never `Owner`s (see `unclassified_items`).
    pub unclassified_items: Vec<UnclassifiedItem>,
}

pub struct Context {
    pub volume_root: PathBuf,
    pub user_profiles: Vec<PathBuf>,
    pub program_dirs: Vec<PathBuf>,
    /// The current user's real Documents / Saved Games (Known Folders); may sit in OneDrive or outside any profile.
    pub documents: Option<PathBuf>,
    pub saved_games: Option<PathBuf>,
}

/// One Known Folder path (`SHGetKnownFolderPath`); None when the call fails.
pub fn known_folder(id: &windows_sys::core::GUID) -> Option<PathBuf> {
    use std::os::windows::ffi::OsStringExt;
    use windows_sys::Win32::System::Com::CoTaskMemFree;
    use windows_sys::Win32::UI::Shell::SHGetKnownFolderPath;
    let mut p: *mut u16 = std::ptr::null_mut();
    // SAFETY: `p` is an out-pointer the API fills (or leaves null); it is freed below either way.
    let hr = unsafe { SHGetKnownFolderPath(id, 0, std::ptr::null_mut(), &mut p) };
    let out = (hr == 0 && !p.is_null()).then(|| {
        let len = (0..).take_while(|&i| unsafe { *p.add(i) } != 0).count();
        PathBuf::from(std::ffi::OsString::from_wide(unsafe { std::slice::from_raw_parts(p, len) }))
    });
    unsafe { CoTaskMemFree(p as *const _) };
    out
}

/// The current user's (Documents, Saved Games); `{USERPROFILE}\Documents` / `Saved Games` when the API fails.
pub fn known_folders() -> (Option<PathBuf>, Option<PathBuf>) {
    use windows_sys::Win32::UI::Shell::{FOLDERID_Documents, FOLDERID_SavedGames};
    let profile = std::env::var_os("USERPROFILE").map(PathBuf::from).filter(|p| !p.as_os_str().is_empty());
    let get = |id, fallback: &str| known_folder(id).or_else(|| profile.as_ref().map(|p| p.join(fallback)));
    (get(&FOLDERID_Documents, "Documents"), get(&FOLDERID_SavedGames, "Saved Games"))
}

impl Context {
    pub fn for_volume(root: &Path) -> Context {
        const SKIP: [&str; 4] = ["public", "default", "default user", "all users"];
        let mut user_profiles: Vec<PathBuf> = std::fs::read_dir(root.join("Users"))
            .into_iter()
            .flatten()
            .flatten()
            .filter(|e| e.path().is_dir() && !SKIP.contains(&e.file_name().to_string_lossy().to_lowercase().as_str()))
            .map(|e| e.path())
            .collect();
        user_profiles.sort();
        let program_dirs = ["Program Files", "Program Files (x86)"]
            .iter()
            .map(|d| root.join(d))
            .filter(|p| p.is_dir())
            .collect();
        let (documents, saved_games) = known_folders();
        Context { volume_root: root.to_path_buf(), user_profiles, program_dirs, documents, saved_games }
    }
}

const FORCED_USER_DATA: (Disposition, &str) = (Disposition::UserData, "설정·세이브");
const EV_UNLINKED: &str = "설치된 프로그램 목록·게임 런처와 연결되지 않음";
const EV_PF: &str = "Program Files 아래 설치 폴더 (설치 목록과 연결 안 됨)";
const EV_LOCAL_PROGRAMS: &str = "사용자별 프로그램 폴더 (AppData\\Local\\Programs)";

fn ev_name(w: &str) -> String {
    format!("폴더 이름 일치: '{w}'")
}

/// Lowercase, `\`-separated, no `\\?\` prefix, no trailing separator: the key form for every reference path.
pub(crate) fn norm(p: &Path) -> String {
    let s = p.to_string_lossy().to_lowercase().replace('/', "\\");
    s.trim_start_matches(r"\\?\").trim_end_matches('\\').to_string()
}

fn strip_corp(s: &str) -> String {
    const CORP: [&str; 8] = ["inc", "llc", "ltd", "corporation", "corp", "co", "gmbh", "sro"];
    let mut toks: Vec<&str> = s.split(|c: char| c == ',' || c.is_whitespace()).filter(|t| !t.is_empty()).collect();
    while toks.len() > 1 && CORP.contains(&normalize_name(toks[toks.len() - 1]).as_str()) {
        toks.pop();
    }
    toks.join(" ")
}

/// R13: drop trailing version numbers, "(64-bit)"-style groups, arch tokens and "version" words.
pub(crate) fn strip_version(name: &str) -> String {
    fn is_version(t: &str) -> bool {
        let t = t.strip_prefix(['v', 'V']).unwrap_or(t);
        !t.is_empty() && t.chars().all(|c| c.is_ascii_digit() || c == '.') && t.starts_with(|c: char| c.is_ascii_digit())
    }
    let mut cur = name.trim().to_string();
    loop {
        let before = cur.clone();
        if cur.ends_with(')') {
            if let Some(i) = cur.rfind('(') {
                cur.truncate(i);
            }
        }
        let mut toks: Vec<&str> = cur.split_whitespace().collect();
        if let Some(last) = toks.last().copied() {
            let n = normalize_name(last);
            let arch = ["x64", "x86", "64bit", "32bit", "amd64", "arm64", "x8664"].contains(&n.as_str());
            if toks.len() > 1 && (is_version(last) || arch || n == "version" || n == "ver") {
                toks.pop();
            }
        }
        cur = toks.join(" ");
        if cur == before {
            return cur;
        }
    }
}

/// Splits the trailing digit/dot run off a word: ("IdeaIC", "2025.2").
/// Only a dotted run (`2025.2`) or 4+ digits (`2025`) counts as a version; a short lone number (`Portal2`, `Foo 2`) is part of the name.
fn tail_run(t: &str) -> (&str, &str) {
    let (b, r) = t.split_at(t.trim_end_matches(|c: char| c.is_ascii_digit() || c == '.').len());
    let r = r.trim_start_matches('.');
    if r.contains('.') || r.len() >= 4 { (b, r) } else { (t, "") }
}

fn parse_ver(run: &str) -> Option<(u32, u32)> {
    let mut p = run.split('.').filter(|x| !x.is_empty());
    let major = p.next()?.parse().ok()?;
    Some((major, p.next().and_then(|x| x.parse().ok()).unwrap_or(0)))
}

/// `IdeaIC2025.2` -> ("IdeaIC", Some((2025, 2))); a name that is only digits keeps itself.
fn split_tail(s: &str) -> (&str, Option<(u32, u32)>) {
    let t = s.trim();
    match tail_run(t) {
        ("", _) => (t, None),
        (b, r) => (b, parse_ver(r)),
    }
}

/// Version at the end of a name (`... 2025.2`, `2025.2.1` -> (2025, 2)); arch words and "(64-bit)" are skipped.
// ponytail: major.minor from the last meaningful word only; a version in the middle of the name gives None.
// A short lone number ("Office 365") is not read as a version: conservative, it just skips the version filter.
fn version_tail(s: &str) -> Option<(u32, u32)> {
    let t = s.split_whitespace().rev().find(|t| {
        let n = normalize_name(t);
        !t.ends_with(')') && !["x64", "x86", "64bit", "32bit", "amd64", "arm64", "x8664", "version", "ver"].contains(&n.as_str())
    })?;
    parse_ver(tail_run(t).1)
}

/// Name keys as written: app name, name without version suffixes, install-folder name.
fn name_keys(a: &InstalledApp) -> Vec<String> {
    let stripped = strip_version(&a.name);
    let mut v = vec![a.name.clone()];
    if !stripped.is_empty() && stripped != a.name {
        v.push(stripped);
    }
    v.extend(install_folder(a));
    v
}

fn install_folder(a: &InstalledApp) -> Option<String> {
    a.install_path.as_ref()?.file_name().map(|n| n.to_string_lossy().into_owned())
}

/// Launcher entries first; one entry per install path.
fn dedup(inv: &Inventory) -> Vec<&InstalledApp> {
    let mut apps: Vec<&InstalledApp> = inv.apps.iter().collect();
    apps.sort_by_key(|a| a.source == SRC_REG);
    let mut seen = HashSet::new();
    apps.retain(|a| a.install_path.as_ref().is_none_or(|p| seen.insert(norm(p))));
    let launcher: HashSet<String> = apps.iter().filter(|a| a.source != SRC_REG).map(|a| normalize_name(&a.name)).collect();
    apps.retain(|a| a.source != SRC_REG || a.install_path.is_some() || !launcher.contains(&normalize_name(&a.name)));
    apps
}

enum Hit {
    App(usize, String),
    Group(String, Vec<usize>),
}

/// Name keys for top-level folder matching (stopwords and short keys never enter).
#[derive(Default)]
struct Index {
    names: HashMap<String, Vec<(usize, String)>>,
    pubs: HashMap<String, (String, Vec<usize>)>,
}

impl Index {
    fn build(apps: &[&InstalledApp], pick: impl Fn(&InstalledApp) -> bool) -> Index {
        let mut ix = Index::default();
        for (i, a) in apps.iter().enumerate().filter(|(_, a)| pick(a)) {
            for written in name_keys(a) {
                let k = normalize_name(&written);
                if !is_stopword(&k) {
                    ix.names.entry(k).or_default().push((i, written));
                }
            }
            if let Some(p) = &a.publisher {
                let written = strip_corp(p);
                let k = normalize_name(&written);
                if !is_stopword(&k) {
                    ix.pubs.entry(k).or_insert_with(|| (written, Vec::new())).1.push(i);
                }
            }
        }
        ix
    }

    /// Exact normalized app-name match only (no publishers).
    fn find_name(&self, folder: &str) -> Option<(usize, String)> {
        let k = normalize_name(folder);
        if is_stopword(&k) {
            return None;
        }
        self.names.get(&k).and_then(|v| v.first()).cloned()
    }

    fn find(&self, folder: &str) -> Option<Hit> {
        if let Some((a, w)) = self.find_name(folder) {
            return Some(Hit::App(a, w));
        }
        let k = normalize_name(folder);
        if is_stopword(&k) {
            return None;
        }
        self.pubs.get(&k).map(|(w, v)| match v.as_slice() {
            [one] if !is_alias_vendor(&k) => Hit::App(*one, w.clone()),
            _ => Hit::Group(w.clone(), v.clone()),
        })
    }
}

#[derive(Clone, Copy)]
enum Special {
    VolRoot,
    Windows,
    SysItem(&'static SystemItem),
    ProgramFiles,
    ProgramData,
    Profile(usize),
}

/// Which app-data root a publisher folder sits in.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Area {
    /// Program Files, Documents, ProgramData ...: exact name match only.
    Other,
    Roaming,
    Local,
    LocalLow,
}

const LOCALLOW: &str = r"AppData\LocalLow";

fn area_of(label: &str) -> Area {
    match label {
        r"AppData\Roaming" => Area::Roaming,
        r"AppData\Local" => Area::Local,
        LOCALLOW => Area::LocalLow,
        _ => Area::Other,
    }
}

/// How a directory's children are classified.
#[derive(Clone, Copy)]
enum Mode {
    None,
    Home(usize),
    AppData,
    Names { label: &'static str, unlinked: bool, forced: bool, docs: bool },
    /// `true`: per-user `<profile>\AppData\Local\Programs` (R21).
    ProgramFiles(bool),
    /// (group, forced user data, parent is an install dir, app-data root) — I4.
    Publisher(usize, bool, bool, Area),
    /// Children of an unmatched 1st-level app-data folder: exact app-name match only (I5); `true` under LocalLow.
    UnlinkedKids(bool),
}

type Disp = Option<(Disposition, &'static str)>;

const DOCS_MODE: Mode = Mode::Names { label: "Documents", unlinked: false, forced: false, docs: true };
const SAVES_MODE: Mode = Mode::Names { label: "Saved Games", unlinked: false, forced: true, docs: false };

/// A user-folder location (`Documents`, `OneDrive`, ...); `user` None = a known folder outside every profile.
fn user_folder(user: Option<usize>, name: &str) -> NewLoc {
    let u = user.map_or("-".to_string(), |u| u.to_string());
    let mut nl = NewLoc::new(OwnerKind::UserFiles, format!("uf:{u}:{}", name.to_lowercase()), name.to_string(), "사용자 폴더".into());
    nl.user = user;
    nl
}

#[derive(Clone, Copy)]
struct Inh {
    cur: Option<usize>,
    disp: Disp,
    want: bool,
    mode: Mode,
    profile: Option<(usize, u8)>,
}

struct NewLoc {
    kind: OwnerKind,
    key: String,
    name: String,
    evidence: String,
    last_played: Option<SystemTime>,
    app_source: Option<&'static str>,
    steam_appid: Option<u32>,
    playtime_min: Option<u64>,
    uninstall: Option<String>,
    uninstall_key: Option<String>,
    in_install: bool,
    forced: bool,
    user: Option<usize>,
    dev_tool: Option<&'static str>,
    shared_name: bool,
    stable_key: Option<String>,
    dev_project: Option<NodeId>,
    backup_whole: bool,
}

impl NewLoc {
    fn new(kind: OwnerKind, key: String, name: String, evidence: String) -> NewLoc {
        NewLoc { kind, key, name, evidence, last_played: None, app_source: None, steam_appid: None, playtime_min: None, uninstall: None, uninstall_key: None, in_install: false, forced: false, user: None, dev_tool: None, shared_name: false, stable_key: None, dev_project: None, backup_whole: false }
    }
}

struct OwnerB {
    kind: OwnerKind,
    name: String,
    last_played: Option<SystemTime>,
    app_source: Option<&'static str>,
    steam_appid: Option<u32>,
    playtime_min: Option<u64>,
    uninstall: Option<String>,
    uninstall_key: Option<String>,
    user: Option<usize>,
    shared_name: bool,
    key: String,
    dev_project: Option<NodeId>,
    dev_tool: Option<&'static str>,
}

struct LocB {
    owner: usize,
    node: NodeId,
    bytes: u64,
    removable: u64,
    user_data: u64,
    vdisk: u64,
    reasons: HashMap<&'static str, u64>,
    roots: Vec<NodeId>,
    ud_roots: Vec<NodeId>,
    in_install: bool,
    evidence: String,
    dev_tool: Option<&'static str>,
    backup_whole: bool,
}

struct Walker<'a> {
    scan: &'a Scan,
    apps: Vec<&'a InstalledApp>,
    ix_all: Index,
    ix_pf: Index,
    groups: Vec<Vec<usize>>,
    installs: HashMap<String, usize>,
    special: HashMap<String, Special>,
    profiles: HashMap<String, usize>,
    profile_paths: Vec<String>,
    profile_names: Vec<String>,
    /// The current user's real Documents (true) / Saved Games (false), by `norm`ed path (A5).
    known: HashMap<String, bool>,
    owners: Vec<OwnerB>,
    owner_keys: HashMap<(OwnerKind, String), usize>,
    locs: Vec<LocB>,
    buf: String,
    /// Per node: its subtree holds a database marker file (a folder that must never be emptied whole).
    db: Vec<bool>,
}

/// One bottom-up pass (children always have larger ids than their parent).
pub(crate) fn db_subtrees(scan: &Scan) -> Vec<bool> {
    let mut db = vec![false; scan.nodes.len()];
    for i in (1..scan.nodes.len()).rev() {
        let n = &scan.nodes[i];
        db[i] |= n.kind == NodeKind::File && is_db_marker(&n.name);
        if let (true, Some(p)) = (db[i], n.parent) {
            db[p as usize] = true;
        }
    }
    db
}

impl<'a> Walker<'a> {
    fn new(scan: &'a Scan, inv: &'a Inventory, ctx: &Context) -> Self {
        let apps = dedup(inv);
        let ix_all = Index::build(&apps, |_| true);
        let ix_pf = Index::build(&apps, |a| a.install_path.is_none());
        let vr = norm(&ctx.volume_root);
        let mut special = HashMap::new();
        special.insert(vr.clone(), Special::VolRoot);
        special.insert(format!("{vr}\\windows"), Special::Windows);
        special.insert(format!("{vr}\\programdata"), Special::ProgramData);
        for (k, item) in system_items() {
            special.insert(format!("{vr}\\{}", k.to_lowercase().replace('/', "\\")), Special::SysItem(item));
        }
        for p in &ctx.program_dirs {
            special.insert(norm(p), Special::ProgramFiles);
        }
        let mut profiles = HashMap::new();
        for (i, p) in ctx.user_profiles.iter().enumerate() {
            profiles.insert(norm(p), i);
            special.insert(norm(p), Special::Profile(i));
        }
        // I2: an install path that is (or contains) a special folder, or sits under Windows, would hijack it.
        let win = format!("{vr}\\windows");
        let users = format!("{vr}\\users");
        let mut guarded: Vec<&str> = special.keys().map(String::as_str).collect();
        guarded.push(&users);
        let under = |p: &str, base: &str| p == base || p.strip_prefix(base).is_some_and(|r| r.starts_with('\\'));
        let installs = apps
            .iter()
            .enumerate()
            .filter_map(|(i, a)| Some((norm(a.install_path.as_ref()?), i)))
            .filter(|(k, _)| !under(k, &win) && !guarded.iter().any(|g| under(g, k)))
            .collect();
        Walker {
            scan,
            apps,
            ix_all,
            ix_pf,
            groups: Vec::new(),
            installs,
            special,
            profiles,
            profile_paths: ctx.user_profiles.iter().map(|p| norm(p)).collect(),
            profile_names: ctx.user_profiles.iter().map(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()).collect(),
            known: [(&ctx.saved_games, false), (&ctx.documents, true)]
                .into_iter()
                .filter_map(|(p, docs)| Some((norm(p.as_ref()?), docs)))
                .filter(|(k, _)| !k.is_empty())
                .collect(),
            owners: Vec::new(),
            owner_keys: HashMap::new(),
            locs: Vec::new(),
            buf: norm(&scan.root_path),
            db: db_subtrees(scan),
        }
    }

    /// Returns (location index, whether removable/user_data are tracked for it).
    fn new_loc(&mut self, nl: NewLoc, node: NodeId) -> (usize, bool) {
        let want = matches!(nl.kind, OwnerKind::Game | OwnerKind::Program | OwnerKind::Unlinked);
        let key = nl.stable_key.unwrap_or_else(|| nl.key.clone());
        let oi = *self.owner_keys.entry((nl.kind, nl.key)).or_insert_with(|| {
            self.owners.push(OwnerB {
                kind: nl.kind,
                name: nl.name,
                last_played: nl.last_played,
                app_source: nl.app_source,
                steam_appid: nl.steam_appid,
                playtime_min: nl.playtime_min,
                uninstall: nl.uninstall,
                uninstall_key: nl.uninstall_key,
                user: nl.user,
                shared_name: nl.shared_name,
                key,
                dev_project: nl.dev_project,
                dev_tool: nl.dev_tool,
            });
            self.owners.len() - 1
        });
        let li = self.locs.len();
        self.locs.push(LocB {
            owner: oi,
            node,
            bytes: 0,
            removable: 0,
            user_data: 0,
            vdisk: 0,
            reasons: HashMap::new(),
            roots: Vec::new(),
            ud_roots: Vec::new(),
            in_install: nl.in_install,
            evidence: nl.evidence,
            dev_tool: nl.dev_tool,
            backup_whole: nl.backup_whole,
        });
        (li, want)
    }

    fn add(&mut self, li: usize, bytes: u64, disp: Disp) {
        let l = &mut self.locs[li];
        l.bytes += bytes;
        match disp {
            Some((Disposition::Removable, r)) => {
                l.removable += bytes;
                *l.reasons.entry(r).or_default() += bytes;
            }
            Some((Disposition::UserData, _)) => l.user_data += bytes,
            _ => {}
        }
    }

    fn app_loc(&self, ai: usize, evidence: String, in_install: bool, forced: bool) -> NewLoc {
        let a = self.apps[ai];
        let kind = if a.kind == AppKind::Game { OwnerKind::Game } else { OwnerKind::Program };
        let mut nl = NewLoc::new(kind, format!("app:{ai}"), a.name.clone(), evidence);
        nl.last_played = a.last_played;
        nl.app_source = Some(a.source);
        nl.steam_appid = a.steam_appid;
        nl.playtime_min = a.playtime_min;
        nl.uninstall = a.uninstall.clone();
        nl.uninstall_key = a.uninstall_key.clone();
        nl.in_install = in_install;
        nl.forced = forced;
        nl.stable_key = Some(format!("app:{}:{}", a.source, normalize_name(&strip_version(&a.name))));
        nl
    }

    fn matched(&mut self, hit: Hit, in_install: bool, forced: bool, area: Area) -> (NewLoc, Mode) {
        match hit {
            Hit::App(ai, w) => (self.app_loc(ai, ev_name(&w), in_install, forced), Mode::None),
            Hit::Group(w, members) => {
                let kind = if members.iter().any(|&i| self.apps[i].kind == AppKind::Game) { OwnerKind::Game } else { OwnerKind::Program };
                let mut nl = NewLoc::new(kind, format!("pub:{}", normalize_name(&w)), format!("{w} 공용 데이터"), ev_name(&w));
                nl.in_install = in_install;
                nl.forced = forced;
                self.groups.push(members);
                (nl, Mode::Publisher(self.groups.len() - 1, forced, in_install, area))
            }
        }
    }

    fn dev_loc(&self, n: NodeId) -> Option<NewLoc> {
        let scan = self.scan;
        let node = &scan.nodes[n as usize];
        let sib: Vec<&str> = node
            .parent
            .map(|p| scan.nodes[p as usize].children.iter().map(|&c| &*scan.nodes[c as usize].name).collect())
            .unwrap_or_default();
        let ch: Vec<&str> = node.children.iter().map(|&c| &*scan.nodes[c as usize].name).collect();
        let hit = dev_cache_for(&scan.path_of(n), &sib, &ch)?;
        let root = self.project_root(n);
        let (key, name) = match root {
            Some(a) => {
                let p = scan.path_of(a);
                match p.file_name() {
                    Some(f) => (format!("dev:{}|{}", norm(&p), hit.tool), format!("{} ({})", f.to_string_lossy(), hit.tool)),
                    None => (format!("dev:|{}", hit.tool), hit.tool.to_string()),
                }
            }
            None => (format!("dev:|{}", hit.tool), hit.tool.to_string()),
        };
        let mut nl = NewLoc::new(OwnerKind::DevCache, key, name, format!("개발 캐시 규칙: {}", hit.tool));
        nl.dev_tool = Some(hit.tool);
        nl.dev_project = root.filter(|&a| scan.path_of(a).file_name().is_some());
        Some(nl)
    }

    /// R12: nearest ancestor with `.git`, else nearest with a project marker file.
    fn project_root(&self, n: NodeId) -> Option<NodeId> {
        const MARKERS: [&str; 4] = ["cargo.toml", "package.json", "pyproject.toml", "setup.py"];
        let scan = self.scan;
        let mut marker = None;
        let mut cur = scan.nodes[n as usize].parent;
        while let Some(a) = cur {
            let kids = &scan.nodes[a as usize].children;
            let has = |f: &dyn Fn(&str) -> bool| kids.iter().any(|&c| f(&scan.nodes[c as usize].name));
            if has(&|k| k.eq_ignore_ascii_case(".git")) {
                return Some(a);
            }
            if marker.is_none() && has(&|k| MARKERS.iter().any(|m| k.eq_ignore_ascii_case(m))) {
                marker = Some(a);
            }
            cur = scan.nodes[a as usize].parent;
        }
        marker
    }

    fn marker_loc(&self, n: NodeId, tool: &'static str) -> NewLoc {
        let p = self.scan.path_of(n);
        let folder = p.file_name().map(|f| f.to_string_lossy().into_owned()).unwrap_or_default();
        let name = match p.parent().and_then(Path::file_name) {
            Some(par) => format!("{}\\{folder} ({tool})", par.to_string_lossy()),
            None => format!("{folder} ({tool})"),
        };
        let mut nl = NewLoc::new(OwnerKind::DevCache, format!("dev:{}|{tool}", norm(&p)), name, format!("개발 캐시 표시 파일: {tool}"));
        nl.dev_tool = Some(tool);
        nl
    }

    fn global_dev_loc(tool: &'static str) -> NewLoc {
        let mut nl = NewLoc::new(OwnerKind::DevCache, format!("dev:|{tool}"), tool.to_string(), format!("개발 캐시 규칙: {tool}"));
        nl.dev_tool = Some(tool);
        nl
    }

    fn walk(&mut self) {
        let scan = self.scan;
        let root = Inh { cur: None, disp: None, want: false, mode: Mode::None, profile: None };
        let mut stack: Vec<(NodeId, usize, Inh)> = vec![(Scan::ROOT, 0, root)];
        while let Some((n, plen, inh)) = stack.pop() {
            let node = &scan.nodes[n as usize];
            if n != Scan::ROOT {
                self.buf.truncate(plen);
                self.buf.push('\\');
                self.buf.push_str(&node.name.to_lowercase());
            }
            let lname = self.buf.rsplit('\\').next().unwrap_or("").to_string();
            let profile = match self.profiles.get(&self.buf) {
                Some(&pi) => Some((pi, 0u8)),
                None => inh.profile.map(|(p, d)| (p, d.saturating_add(1))),
            };

            let mut new: Option<NewLoc> = None;
            let mut mode = Mode::None;
            let mut is_vol_root = false;

            let in_install = inh.cur.is_some_and(|li| self.locs[li].in_install && inh.want);
            // R20: below <profile>\AppData\* or inside a profile dot-dir, node_modules etc. are runtime, not dev cache
            let runtime_area = profile.is_some_and(|(pi, d)| {
                let top = self.buf.get(self.profile_paths[pi].len() + 1..).and_then(|r| r.split('\\').next()).unwrap_or("");
                d >= 2 && (top == "appdata" || top.starts_with('.'))
            });
            if !in_install && !runtime_area && is_dev_cache_name(&lname) {
                new = self.dev_loc(n);
            }
            if new.is_none() {
                if let Some((pi, _)) = profile.filter(|&(_, d)| d <= 4) {
                    if let Some(tool) = known_dev_cache_path(Path::new(&self.buf), Path::new(&self.profile_paths[pi])) {
                        new = Some(Self::global_dev_loc(tool));
                    }
                }
            }
            if new.is_none() && !in_install && !self.installs.contains_key(&self.buf) && !self.special.contains_key(&self.buf) {
                let ch: Vec<&str> = node.children.iter().map(|&c| &*scan.nodes[c as usize].name).collect();
                if let Some(tool) = dev_marker_for(&ch) {
                    new = Some(self.marker_loc(n, tool));
                }
            }
            if new.is_none() {
                if let Some(&ai) = self.installs.get(&self.buf) {
                    new = Some(self.app_loc(ai, self.apps[ai].source.to_string(), true, false));
                }
            }
            if new.is_none() {
                match self.special.get(&self.buf).copied() {
                    Some(Special::VolRoot) => is_vol_root = true,
                    Some(Special::Windows) => {
                        new = Some(NewLoc::new(OwnerKind::System, "sys:windows".into(), "Windows".into(), "Windows 시스템 폴더".into()))
                    }
                    Some(Special::SysItem(it)) => {
                        new = Some(NewLoc::new(OwnerKind::System, format!("sys:{}", it.label), it.label.to_string(), it.label.to_string()))
                    }
                    Some(Special::ProgramFiles) => mode = Mode::ProgramFiles(false),
                    Some(Special::ProgramData) => mode = Mode::Names { label: "ProgramData", unlinked: true, forced: false, docs: false },
                    Some(Special::Profile(pi)) => mode = Mode::Home(pi),
                    None => {}
                }
            }
            if new.is_none() && matches!(mode, Mode::None) {
                // A5: the real Documents / Saved Games get the same location and rules as `{profile}\Documents`,
                // wherever they are (carved out of a OneDrive location, or outside any profile); never a drive root
                // (that would make the whole drive Documents)
                match self.known.get(&self.buf).filter(|_| !is_vol_root) {
                    Some(&docs) => {
                        let user = profile.map(|(p, _)| p);
                        (new, mode) = if docs { (Some(user_folder(user, "Documents")), DOCS_MODE) } else { (Some(user_folder(user, "Saved Games")), SAVES_MODE) };
                    }
                    None => self.by_parent_mode(n, &lname, &inh, profile, &mut new, &mut mode),
                }
            }

            let mut cur = inh.cur;
            let mut disp = inh.disp;
            let mut want = inh.want;
            // disp judged at this node (not inherited): a removable one makes this folder a delete root
            let mut judged_here = false;
            if let Some(nl) = new {
                let is_dev = nl.kind == OwnerKind::DevCache;
                let forced = nl.forced;
                let (li, w) = self.new_loc(nl, n);
                if is_dev {
                    // whole subtree belongs to the dev cache; a dir's allocated already sums its leaves
                    self.add(li, node.allocated, None);
                    self.locs[li].vdisk += rules::vdisk_under(self.scan, n);
                    continue;
                }
                cur = Some(li);
                want = w;
                judged_here = true;
                // the root folder's own name counts too (an unlinked "Temp" is 캐시)
                disp = if forced {
                    Some(FORCED_USER_DATA)
                } else if w {
                    disposition_for(Path::new(&*node.name), true).map(|h| (h.disposition, h.reason))
                } else {
                    None
                };
            } else if want && disp.is_none() && n != Scan::ROOT {
                disp = disposition_for(Path::new(&*node.name), true).map(|h| (h.disposition, h.reason));
                judged_here = true;
            }
            // a "cache" folder holding a database (e.g. a browser profile) is not removable as a whole;
            // its insides are judged on their own names
            if judged_here && self.db[n as usize] && matches!(disp, Some((Disposition::Removable, _))) {
                disp = None;
            }
            if let (true, true, Some(li), Some((d, _))) = (judged_here, want, cur, disp) {
                match d {
                    Disposition::Removable => self.locs[li].roots.push(n),
                    Disposition::UserData => self.locs[li].ud_roots.push(n),
                    _ => {}
                }
            }

            let child = Inh { cur, disp, want, mode, profile };
            for &c in &node.children {
                match scan.nodes[c as usize].kind {
                    NodeKind::Dir => stack.push((c, self.buf.len(), child)),
                    NodeKind::File => self.file(c, is_vol_root, &child),
                    _ => {}
                }
            }
        }
    }

    fn file(&mut self, c: NodeId, is_vol_root: bool, inh: &Inh) {
        let ch = &self.scan.nodes[c as usize];
        let bytes = ch.allocated;
        let mut own: Option<NewLoc> = None;
        if is_vol_root {
            let key = format!("{}\\{}", self.buf, ch.name.to_lowercase());
            if let Some(Special::SysItem(it)) = self.special.get(&key).copied() {
                own = Some(NewLoc::new(OwnerKind::System, format!("sys:{}", it.label), it.label.to_string(), it.label.to_string()));
            }
        }
        if let Some(nl) = own {
            let (li, _) = self.new_loc(nl, c);
            self.add(li, bytes, None);
            return;
        }
        let Some(li) = inh.cur else { return };
        let vdisk = is_virtual_disk(&ch.name);
        let disp = if inh.want && !vdisk {
            inh.disp.or_else(|| {
                let scan = self.scan;
                let d = disposition_for(Path::new(&*ch.name), false).map(|h| (h.disposition, h.reason)).filter(|_| {
                    let sib = ch.parent.into_iter().flat_map(|p| &scan.nodes[p as usize].children).map(|&s| &*scan.nodes[s as usize].name);
                    !is_database_log(&ch.name, sib)
                });
                match d {
                    Some((Disposition::Removable, _)) => self.locs[li].roots.push(c),
                    Some((Disposition::UserData, _)) => self.locs[li].ud_roots.push(c),
                    _ => {}
                }
                d
            })
        } else {
            None
        };
        self.add(li, bytes, disp);
        if vdisk {
            self.locs[li].vdisk += bytes;
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn name_or_unlinked(&mut self, name: &str, label: &str, unlinked: bool, forced: bool, profile: Option<(usize, u8)>, new: &mut Option<NewLoc>, mode: &mut Mode) {
        // LocalLow: the company folder is never linked to one owner; its game folders are (level 2)
        let hit = self.ix_all.find(name).map(|h| match h {
            Hit::App(ai, w) if label == LOCALLOW && self.ix_all.find_name(name).is_none() => Hit::Group(w, vec![ai]),
            h => h,
        });
        if let Some(hit) = hit {
            let (nl, m) = self.matched(hit, false, forced, area_of(label));
            *new = Some(nl);
            *mode = m;
        } else if unlinked {
            let shown = if label.is_empty() { name.to_string() } else { format!("{label}\\{name}") };
            let mut nl = NewLoc::new(OwnerKind::Unlinked, format!("ul:{}", self.buf), shown, EV_UNLINKED.into());
            nl.user = profile.map(|(p, _)| p);
            nl.shared_name = is_shared_name(&normalize_name(name));
            *new = Some(nl);
            if !label.is_empty() {
                *mode = Mode::UnlinkedKids(label == LOCALLOW);
            }
        }
    }

    fn by_parent_mode(&mut self, n: NodeId, lname: &str, inh: &Inh, profile: Option<(usize, u8)>, new: &mut Option<NewLoc>, mode: &mut Mode) {
        let name = &*self.scan.nodes[n as usize].name;
        match inh.mode {
            Mode::None => {}
            Mode::Home(pi) => {
                let folder = |name: &str| user_folder(Some(pi), name);
                match lname {
                    "appdata" => *mode = Mode::AppData,
                    "documents" => {
                        *new = Some(folder(name));
                        *mode = DOCS_MODE;
                    }
                    "saved games" => {
                        *new = Some(folder(name));
                        *mode = SAVES_MODE;
                    }
                    "desktop" | "downloads" | "pictures" | "videos" | "music" => *new = Some(folder(name)),
                    s if s.starts_with("onedrive") => *new = Some(folder(name)),
                    s if s.starts_with('.') => self.name_or_unlinked(name, "", true, false, profile, new, mode),
                    _ => {}
                }
            }
            Mode::AppData => {
                let label = match lname {
                    "local" => r"AppData\Local",
                    "roaming" => r"AppData\Roaming",
                    "locallow" => r"AppData\LocalLow",
                    _ => return,
                };
                *mode = Mode::Names { label, unlinked: true, forced: false, docs: false };
            }
            Mode::Names { label, unlinked, forced, docs } => {
                if docs && lname == "my games" {
                    *mode = Mode::Names { label: r"Documents\My Games", unlinked: false, forced: true, docs: false };
                } else if label == r"AppData\Local" && lname == "programs" {
                    *mode = Mode::ProgramFiles(true);
                } else {
                    self.name_or_unlinked(name, label, unlinked, forced, profile, new, mode);
                }
            }
            Mode::ProgramFiles(local) => {
                let ix = if local { &self.ix_all } else { &self.ix_pf };
                let (mut nl, m) = match ix.find(name) {
                    Some(hit) => self.matched(hit, true, false, Area::Other),
                    None => {
                        let ev = if local { EV_LOCAL_PROGRAMS } else { EV_PF };
                        let mut nl = NewLoc::new(OwnerKind::Program, format!("pf:{}", self.buf), name.to_string(), ev.into());
                        nl.user = profile.filter(|_| local).map(|(p, _)| p);
                        (nl, Mode::None)
                    }
                };
                nl.in_install = true;
                *new = Some(nl);
                *mode = m;
            }
            Mode::UnlinkedKids(locallow) => {
                // LocalLow\{company}\{game}: the game folder equals an owner name, version stripped
                let hit = self.ix_all.find_name(name).or_else(|| locallow.then(|| self.ix_all.find_name(split_tail(name).0)).flatten());
                if let Some((ai, w)) = hit {
                    let mut nl = self.app_loc(ai, ev_name(&w), false, false);
                    nl.backup_whole = locallow;
                    *new = Some(nl);
                }
            }
            Mode::Publisher(g, forced, in_install, area) => {
                let k = normalize_name(name);
                let exact = self.groups[g].iter().find_map(|&ai| {
                    let a = self.apps[ai];
                    name_keys(a).into_iter().find(|w| normalize_name(w) == k).map(|w| (ai, w))
                });
                let found = exact.or_else(|| {
                    let ai = match area {
                        Area::LocalLow => self.locallow_game(g, name),
                        Area::Roaming | Area::Local => self.vendor_product_owner(g, name),
                        Area::Other => None,
                    }?;
                    Some((ai, self.apps[ai].name.clone()))
                });
                if let Some((ai, w)) = found {
                    let mut nl = self.app_loc(ai, ev_name(&w), in_install, forced);
                    nl.backup_whole = matches!(area, Area::Roaming | Area::LocalLow);
                    *new = Some(nl);
                }
            }
        }
    }

    /// LocalLow\{company}\{game}: folder name without version equals exactly one owner's name without version.
    fn locallow_game(&self, g: usize, folder: &str) -> Option<usize> {
        let bk = normalize_name(split_tail(folder).0);
        let mut hits = self.groups[g].iter().copied().filter(|&ai| !is_stopword(&bk) && normalize_name(&strip_version(&self.apps[ai].name)) == bk);
        let one = hits.next();
        one.filter(|_| hits.next().is_none())
    }

    /// Roaming\{vendor}\{product}: folder prefix of the owner name (or the vendor alias table), plus the same major.minor
    /// when both sides have a version. More than one owner left -> no link.
    fn vendor_product_owner(&self, g: usize, folder: &str) -> Option<usize> {
        let (base, fver) = split_tail(folder);
        let bk = normalize_name(base);
        if is_stopword(&bk) {
            return None;
        }
        let mut hits = self.groups[g].iter().copied().filter(|&ai| {
            let a = self.apps[ai];
            let ok = normalize_name(&strip_version(&a.name));
            let vendor = a.publisher.as_deref().map(|p| normalize_name(&strip_corp(p))).unwrap_or_default();
            // the alias table, when it knows the folder's product, decides alone: the owner's own (longest) product must equal it
            let name_ok = match vendor_product(&vendor, &bk) {
                Some(p) => owner_product(&vendor, &ok) == Some(p),
                None => !is_stopword(&ok) && (ok.starts_with(&bk) || bk.starts_with(&ok)),
            };
            let over = version_tail(&a.name).or_else(|| a.version.as_deref().and_then(version_tail));
            name_ok && fver.zip(over).is_none_or(|(f, o)| f == o)
        });
        let one = hits.next();
        one.filter(|_| hits.next().is_none())
    }

    fn finish(self) -> Attribution {
        let Walker { scan, owners, locs, profile_names, .. } = self;
        let mut per_owner: Vec<Vec<Location>> = owners.iter().map(|_| Vec::new()).collect();
        for l in locs.into_iter().filter(|l| l.bytes > 0) {
            let (removable, reasons) = match l.dev_tool {
                Some(t) => {
                    let b = l.bytes.saturating_sub(l.vdisk);
                    (b, vec![(t, b)])
                },
                None => {
                    let mut r: Vec<_> = l.reasons.into_iter().collect();
                    r.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(b.0)));
                    (l.removable, r)
                }
            };
            per_owner[l.owner].push(Location {
                node: l.node,
                bytes: l.bytes,
                removable,
                user_data: l.user_data,
                virtual_disk: l.vdisk,
                removable_reasons: reasons,
                removable_roots: l.roots,
                user_data_roots: l.ud_roots,
                in_install_dir: l.in_install,
                evidence: l.evidence,
                backup_whole: l.backup_whole,
            });
        }
        let mut out: Vec<(Owner, Option<usize>)> = owners
            .into_iter()
            .zip(per_owner)
            .filter(|(_, locations)| !locations.is_empty())
            .map(|(o, mut locations)| {
                locations.sort_by(|a, b| b.bytes.cmp(&a.bytes).then(a.node.cmp(&b.node)));
                let evidence = locations.iter().find(|l| l.in_install_dir).unwrap_or(&locations[0]).evidence.clone();
                let owner = Owner {
                    id: 0,
                    kind: o.kind,
                    name: o.name,
                    evidence,
                    bytes: locations.iter().map(|l| l.bytes).sum(),
                    removable: locations.iter().map(|l| l.removable).sum(),
                    user_data: locations.iter().map(|l| l.user_data).sum(),
                    last_played: o.last_played,
                    app_source: o.app_source,
                    steam_appid: o.steam_appid,
                    playtime_min: o.playtime_min,
                    uninstall: o.uninstall,
                    uninstall_key: o.uninstall_key,
                    locations,
                    shared_name: o.shared_name,
                    key: o.key,
                    dev_project: o.dev_project,
                    dev_tool: o.dev_tool,
                };
                (owner, o.user)
            })
            .collect();
        // R8: prefix "<user>\" only when more than one profile has data
        let users: HashSet<usize> = out.iter().filter_map(|(_, u)| *u).collect();
        if users.len() > 1 {
            for (o, u) in out.iter_mut() {
                if let Some(u) = u {
                    o.name = format!("{}\\{}", profile_names[*u], o.name);
                }
            }
        }
        out.sort_by(|a, b| {
            (a.0.kind as u8, std::cmp::Reverse(a.0.bytes), &a.0.name).cmp(&(b.0.kind as u8, std::cmp::Reverse(b.0.bytes), &b.0.name))
        });
        let owned: u64 = out.iter().map(|(o, _)| o.bytes).sum();
        let unlinked = out.iter().filter(|(o, _)| o.kind == OwnerKind::Unlinked).map(|(o, _)| o.bytes).sum();
        let owners = out
            .into_iter()
            .enumerate()
            .map(|(i, (mut o, _))| {
                o.id = i as OwnerId;
                o
            })
            .collect();
        Attribution { owners, unclassified: scan.scanned_allocated().saturating_sub(owned), unlinked, unclassified_items: Vec::new() }
    }
}

pub fn attribute(scan: &Scan, inv: &Inventory, ctx: &Context) -> Attribution {
    let mut w = Walker::new(scan, inv, ctx);
    w.walk();
    let mut a = w.finish();
    a.unclassified_items = unclassified_items(scan, &a.owners);
    a
}

#[cfg(test)]
mod tests {
    use super::strip_version;

    #[test]
    fn strips_version_arch_and_version_words() {
        assert_eq!(strip_version("Notion 4.1.0"), "Notion");
        assert_eq!(strip_version("Foo v2"), "Foo");
        assert_eq!(strip_version("Foo 2024"), "Foo");
        assert_eq!(strip_version("Foo 1.2.3.4"), "Foo");
        assert_eq!(strip_version("7-Zip 24.05 (x64)"), "7-Zip");
        assert_eq!(strip_version("Foo (64-bit) x64 version 3"), "Foo");
        assert_eq!(strip_version("Foo Launcher"), "Foo Launcher");
        assert_eq!(strip_version("2024"), "2024");
    }
}
