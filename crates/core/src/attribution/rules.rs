use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use serde::Deserialize;

use crate::system::SystemItem;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Disposition {
    Body,
    Removable,
    UserData,
}

#[derive(Debug, PartialEq, Eq)]
pub struct DispositionHit {
    pub disposition: Disposition,
    pub reason: &'static str,
}

#[derive(Debug, PartialEq, Eq)]
pub struct DevCacheHit {
    pub tool: &'static str,
    pub project_dir: Option<PathBuf>,
}

#[derive(Deserialize)]
struct DispositionRule {
    kind: String,
    reason: String,
    dirs: Vec<String>,
    exts: Vec<String>,
}

/// `deletable` (default true) and the reason shown when it is not (`blocked`).
#[derive(Deserialize)]
struct Gate {
    #[serde(default = "yes")]
    deletable: bool,
    blocked: Option<String>,
}

fn yes() -> bool {
    true
}

#[derive(Deserialize)]
struct DevCacheRule {
    dir: String,
    tool: String,
    need: String,
    #[serde(flatten)]
    gate: Gate,
}

#[derive(Deserialize)]
struct KnownPath {
    base: String,
    rel: String,
    tool: String,
    #[serde(flatten)]
    gate: Gate,
}

#[derive(Deserialize)]
struct DevMarker {
    file: String,
    tool: String,
    #[serde(flatten)]
    gate: Gate,
}

#[derive(Deserialize)]
struct VirtualDisk {
    exts: Vec<String>,
}

#[derive(Deserialize)]
struct Stopwords {
    words: Vec<String>,
}

#[derive(Deserialize)]
struct VendorAlias {
    vendor: String,
    product: String,
    folder_prefixes: Vec<String>,
}

#[derive(Deserialize)]
struct SystemRaw {
    key: String,
    label: String,
    note: String,
}

#[derive(Deserialize)]
pub(crate) struct SuggestCfg {
    pub idle_days: u64,
    pub small_bytes: u64,
    pub stale_days: u64,
    pub notice_share: f64,
    pub notice_recent_days: u64,
    pub unknown_min_bytes: u64,
    pub skip_dirs: Vec<String>,
}

#[derive(Deserialize)]
pub(crate) struct SettingRule {
    pub label: String,
    pub counted: bool,
    pub lose: String,
    pub how: String,
}

#[derive(Deserialize)]
pub(crate) struct UsageCfg {
    pub exclude_contains: Vec<String>,
    pub exclude_exact: Vec<String>,
}

#[derive(Deserialize)]
pub(crate) struct BackupCfg {
    pub big_bytes: u64,
    pub browser_dirs: Vec<String>,
    pub group_over: usize,
}

#[derive(Deserialize)]
struct Rules {
    backup: BackupCfg,
    suggest: SuggestCfg,
    usage: UsageCfg,
    setting: Vec<SettingRule>,
    system: Vec<SystemRaw>,
    disposition: Vec<DispositionRule>,
    dev_cache: Vec<DevCacheRule>,
    known_path: Vec<KnownPath>,
    dev_marker: Vec<DevMarker>,
    virtual_disk: VirtualDisk,
    stopwords: Stopwords,
    #[serde(default)]
    vendor_alias: Vec<VendorAlias>,
}

fn rules() -> &'static Rules {
    static RULES: OnceLock<Rules> = OnceLock::new();
    RULES.get_or_init(|| {
        let r: Rules = toml::from_str(include_str!("../../rules/attribution.toml")).expect("attribution.toml parses");
        for d in &r.dev_cache {
            let ok = d.need.is_empty()
                || matches!(d.need.split_once(':'), Some(("sibling" | "child", n)) if !n.is_empty());
            assert!(ok, "attribution.toml: unknown need {:?} for {}", d.need, d.dir);
        }
        for (tool, g) in gates(&r) {
            assert!(g.deletable || g.blocked.is_some(), "attribution.toml: {tool} is not deletable but has no blocked");
        }
        r
    })
}

fn gates(r: &Rules) -> impl Iterator<Item = (&str, &Gate)> {
    let a = r.dev_cache.iter().map(|d| (d.tool.as_str(), &d.gate));
    let b = r.known_path.iter().map(|k| (k.tool.as_str(), &k.gate));
    let c = r.dev_marker.iter().map(|m| (m.tool.as_str(), &m.gate));
    a.chain(b).chain(c)
}

/// `Err(reason)` when a dev cache of this tool must not be deleted. A tool no rule names is never deletable.
pub fn dev_tool_deletable(tool: &str) -> Result<(), &'static str> {
    let mut found = false;
    for (_, g) in gates(rules()).filter(|(t, _)| *t == tool) {
        if !g.deletable {
            return Err(g.blocked.as_deref().unwrap_or_default());
        }
        found = true;
    }
    if found { Ok(()) } else { Err("규칙에 없는 개발 캐시라 직접 정리해 주세요") }
}

pub(crate) fn suggest_cfg() -> &'static SuggestCfg {
    &rules().suggest
}

pub(crate) fn backup_cfg() -> &'static BackupCfg {
    &rules().backup
}

pub(crate) fn usage_cfg() -> &'static UsageCfg {
    &rules().usage
}

pub(crate) fn settings() -> &'static [SettingRule] {
    &rules().setting
}

pub(crate) fn system_items() -> &'static [(&'static str, SystemItem)] {
    // ponytail: leaks ~20 short strings once, to keep SystemItem's &'static str fields.
    static ITEMS: OnceLock<Vec<(&'static str, SystemItem)>> = OnceLock::new();
    ITEMS.get_or_init(|| {
        let leak = |s: &String| -> &'static str { Box::leak(s.clone().into_boxed_str()) };
        rules().system.iter().map(|r| (leak(&r.key), SystemItem { label: leak(&r.label), note: leak(&r.note) })).collect()
    })
}

fn lower(s: &std::ffi::OsStr) -> String {
    s.to_string_lossy().to_lowercase()
}

/// First matching component wins, walking from the owner root downward.
pub fn disposition_for(rel_from_owner_root: &Path, is_dir: bool) -> Option<DispositionHit> {
    let comps: Vec<String> = rel_from_owner_root.components().map(|c| lower(c.as_os_str())).collect();
    let last = comps.len().checked_sub(1)?;
    for (i, name) in comps.iter().enumerate() {
        let dir = i < last || is_dir;
        let ext = if dir { None } else { name.rsplit_once('.').map(|(_, e)| e) };
        for r in &rules().disposition {
            let hit = if dir { r.dirs.contains(name) } else { ext.is_some_and(|e| r.exts.iter().any(|x| x == e)) };
            if hit {
                let disposition = if r.kind == "user_data" { Disposition::UserData } else { Disposition::Removable };
                return Some(DispositionHit { disposition, reason: &r.reason });
            }
        }
    }
    None
}

/// Cheap pre-check so callers only build sibling/child lists for candidate names.
pub(crate) fn is_dev_cache_name(lower: &str) -> bool {
    rules().dev_cache.iter().any(|r| r.dir == lower)
}

pub fn dev_cache_for(dir: &Path, siblings: &[&str], children: &[&str]) -> Option<DevCacheHit> {
    let name = lower(dir.file_name()?);
    let has = |list: &[&str], n: &str| list.iter().any(|s| s.eq_ignore_ascii_case(n));
    let r = rules().dev_cache.iter().find(|r| {
        r.dir == name
            && match r.need.split_once(':') {
                Some(("sibling", n)) => has(siblings, n),
                Some(("child", n)) => has(children, n),
                _ => true,
            }
    })?;
    Some(DevCacheHit { tool: &r.tool, project_dir: dir.parent().map(Path::to_path_buf) })
}

/// A folder holding one of these files is a dev cache whatever it is called (first toml match wins).
pub(crate) fn dev_marker_for(children: &[&str]) -> Option<&'static str> {
    rules().dev_marker.iter().find(|m| children.iter().any(|c| c.eq_ignore_ascii_case(&m.file))).map(|m| m.tool.as_str())
}

pub fn known_dev_cache_path(path: &Path, user_profile: &Path) -> Option<&'static str> {
    let local = user_profile.join("AppData").join("Local");
    let p = path.to_string_lossy().to_lowercase();
    let under = |base: &Path, rel: &str| {
        let full = base.join(rel).to_string_lossy().to_lowercase();
        p == full || p.strip_prefix(&full).is_some_and(|rest| rest.starts_with('\\'))
    };
    for k in &rules().known_path {
        let base = if k.base == "local" { &local } else { user_profile };
        if under(base, &k.rel) {
            return Some(&k.tool);
        }
    }
    None
}

/// Allocated bytes of virtual-disk files in the subtree (skipped at execution, never "removable").
pub fn vdisk_under(scan: &crate::scan::Scan, n: crate::scan::NodeId) -> u64 {
    let (mut sum, mut st) = (0, vec![n]);
    while let Some(id) = st.pop() {
        let x = &scan.nodes[id as usize];
        if x.kind == crate::scan::NodeKind::File && is_virtual_disk(&x.name) {
            sum += x.allocated;
        }
        st.extend_from_slice(&x.children);
    }
    sum
}

/// Virtual disk (배포판·볼륨 전체가 든 파일). Counted in its folder's owner, never as removable.
pub fn is_virtual_disk(file_name: &str) -> bool {
    Path::new(file_name).extension().is_some_and(|e| rules().virtual_disk.exts.iter().any(|x| e.eq_ignore_ascii_case(x)))
}

/// A `*.log` that is a database's write-ahead log (LevelDB: `CURRENT`/`MANIFEST-*`; ESE: `*.chk`/`*.edb`/`*.jrs`
/// beside it). In small stores that log IS the data, so it is never removable.
pub fn is_database_log<'a>(file_name: &str, mut siblings: impl Iterator<Item = &'a str>) -> bool {
    file_name.to_ascii_lowercase().ends_with(".log") && siblings.any(is_db_marker)
}

/// A file that marks its folder as a database store (LevelDB `CURRENT`/`MANIFEST-*`, ESE `*.chk`/`*.edb`/`*.jrs`,
/// SQLite `*.sqlite`/`*.sqlite3`/`*.db` and its `*-wal`/`*-shm`/`*-journal`). `Thumbs.db` (Explorer's preview cache) is not one.
pub fn is_db_marker(file_name: &str) -> bool {
    let s = file_name.to_ascii_lowercase();
    s != "thumbs.db"
        && (s == "current"
            || s.starts_with("manifest-")
            || [".chk", ".edb", ".jrs", ".sqlite", ".sqlite3", ".db", "-wal", "-shm", "-journal"].iter().any(|e| s.ends_with(e)))
}

pub fn normalize_name(s: &str) -> String {
    s.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

/// Vendor with an alias table: its publisher bundle is kept even for a single owner, so product folders can be matched one by one.
pub(crate) fn is_alias_vendor(vendor_norm: &str) -> bool {
    rules().vendor_alias.iter().any(|a| a.vendor == vendor_norm)
}

/// The owner's own product: the longest alias product its normalized name starts with.
pub(crate) fn owner_product(vendor_norm: &str, owner_norm: &str) -> Option<&'static str> {
    rules().vendor_alias.iter().filter(|a| a.vendor == vendor_norm && owner_norm.starts_with(a.product.as_str())).map(|a| a.product.as_str()).max_by_key(|p| p.len())
}

/// Product (normalized name) whose folder prefix is the longest one `folder_norm_no_ver` starts with.
pub(crate) fn vendor_product(vendor_norm: &str, folder_norm_no_ver: &str) -> Option<&'static str> {
    rules()
        .vendor_alias
        .iter()
        .filter(|a| a.vendor == vendor_norm)
        .flat_map(|a| a.folder_prefixes.iter().filter(|p| folder_norm_no_ver.starts_with(p.as_str())).map(move |p| (p.len(), a.product.as_str())))
        .max_by_key(|(n, _)| *n)
        .map(|(_, p)| p)
}

pub fn is_stopword(normalized: &str) -> bool {
    normalized.chars().count() < 4 || is_shared_name(normalized)
}

/// R21: listed stopword (a folder name many programs share), without the length rule.
pub fn is_shared_name(normalized: &str) -> bool {
    rules().stopwords.words.iter().any(|w| w == normalized)
}

#[cfg(test)]
mod tests {
    #[test]
    fn db_marker_sqlite() {
        for f in ["a.sqlite", "b.SQLITE3", "c.db", "d.db-wal", "x-wal", "x-shm", "x-journal"] {
            assert!(super::is_db_marker(f), "{f}");
        }
        for f in ["Thumbs.db", "thumbs.DB", "desktop.ini"] {
            assert!(!super::is_db_marker(f), "{f}");
        }
    }

    use super::*;

    fn d(p: &str, dir: bool) -> Option<DispositionHit> {
        disposition_for(Path::new(p), dir)
    }

    #[test]
    fn logs_and_cache_are_removable() {
        let h = d("Logs", true).unwrap();
        assert_eq!((h.disposition, h.reason), (Disposition::Removable, "로그"));
        assert_eq!(d("x\\ShaderCache", true).unwrap().reason, "캐시");
        assert_eq!(d("a.old", false).unwrap().reason, "업데이트 후 남은 이전 파일");
        assert_eq!(d("crash.dmp", false).unwrap().disposition, Disposition::Removable);
        assert_eq!(d("x\\a.log", false).unwrap().reason, "로그");
    }

    #[test]
    fn saves_are_user_data() {
        assert_eq!(d("Saved", true).unwrap().disposition, Disposition::UserData);
        assert_eq!(d("Replays", true).unwrap().disposition, Disposition::UserData);
        assert_eq!(d("Saved\\slot1.sav", false).unwrap().reason, "설정·세이브");
    }

    #[test]
    fn body_when_no_rule() {
        assert!(d("Game\\data.wad", false).is_none());
        assert!(d("", true).is_none());
    }

    #[test]
    fn target_needs_cargo_toml() {
        let hit = dev_cache_for(Path::new("C:\\p\\disk-god\\target"), &["Cargo.toml", "src"], &[]).unwrap();
        assert_eq!(hit.tool, "Rust 빌드 캐시");
        assert_eq!(hit.project_dir, Some(PathBuf::from("C:\\p\\disk-god")));
        assert!(dev_cache_for(Path::new("C:\\p\\x\\target"), &["src"], &[]).is_none());
    }

    #[test]
    fn venv_needs_pyvenv_cfg() {
        assert!(dev_cache_for(Path::new("C:\\p\\.venv"), &[], &["pyvenv.cfg"]).is_some());
        assert!(dev_cache_for(Path::new("C:\\p\\.venv"), &[], &["a"]).is_none());
    }

    #[test]
    fn dist_and_pycache() {
        let dist = Path::new("C:\\p\\web\\dist");
        assert_eq!(dev_cache_for(dist, &["package.json"], &[]).unwrap().tool, "JS 빌드 결과(dist)");
        assert!(dev_cache_for(dist, &["index.html"], &[]).is_none());
        assert!(dev_cache_for(Path::new("C:\\p\\__pycache__"), &[], &[]).is_some());
    }

    #[test]
    fn node_modules_always() {
        assert!(dev_cache_for(Path::new("C:\\p\\Node_Modules"), &[], &[]).is_some());
    }

    #[test]
    fn known_global_caches() {
        let prof = Path::new("C:\\Users\\a");
        assert!(known_dev_cache_path(Path::new("C:\\Users\\a\\AppData\\Local\\npm-cache"), prof).is_some());
        assert!(known_dev_cache_path(Path::new("C:\\Users\\a\\AppData\\Local\\pip\\Cache\\x"), prof).is_some());
        assert!(known_dev_cache_path(Path::new("C:\\Users\\a\\.rustup"), prof).is_some());
        assert!(is_virtual_disk("Disk.VHDX") && is_virtual_disk("a.vmdk") && !is_virtual_disk("a.vhdx.txt"));
        assert!(known_dev_cache_path(Path::new("C:\\Users\\a\\Documents"), prof).is_none());
    }

    #[test]
    fn normalize_and_stopwords() {
        assert_eq!(normalize_name("Riot Games"), "riotgames");
        assert_eq!(normalize_name("a_b-C.d"), "abcd");
        assert!(is_stopword("google") && is_stopword("abc"));
        assert!(!is_stopword("riotgames"));
        for w in ["games", "game", "launcher", "client", "live", "bin", "commonfiles"] {
            assert!(is_stopword(w) && is_shared_name(w), "{w}");
        }
        assert!(!is_shared_name("abc"));
    }
}
