mod actions_log;
mod diag;
mod elevation;
mod settings;
mod state;
mod uninstall_cmds;

use actions_log::{LogEntry, LogItem, SkipCounts};
use disk_god_core::cleanup::{self, CleanupPlan, CleanupResult, SkipReason};
use std::sync::atomic::Ordering;
use disk_god_core::attribution::inventory::collect_inventory;
use disk_god_core::attribution::top_items;
use disk_god_core::attribution::{attribute, Attribution, Context, Owner, OwnerId, OwnerKind};
use disk_god_core::scan::{self, NodeId, NodeKind, Scan};
use disk_god_core::suggest::{suggest, SuggestKind, Suggestion};
use disk_god_core::system::{SystemItem, MFT_ITEM};
use disk_god_core::usage::{attach, read_records, OwnerUsage};
use disk_god_core::volume::{mft_size, volume_info, volume_root};
use serde::Serialize;
use state::AppState;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tauri::{AppHandle, Emitter, Manager, State};

#[derive(Serialize)]
pub struct ScanSummary {
    root_id: u32,
    root_path: String,
    total: u64,
    used: u64,
    scanned: u64,
    unscannable: u64,
    skipped_count: usize,
    finished_at: String,
    mft: u64,
    unexplained: u64,
    is_volume_root: bool,
    elevated: bool,
    unclassified: u64,
    unlinked: u64,
    inventory_warnings: usize,
}

#[derive(Serialize)]
pub struct OwnerRow {
    id: u32,
    kind: &'static str,
    name: String,
    evidence: String,
    bytes: u64,
    removable: u64,
    user_data: u64,
    last_used: Option<i64>,
    last_source: Option<&'static str>,
    playtime_min: Option<u64>,
    shared_name: bool,
}

#[derive(Serialize)]
pub struct LocationRow {
    node_id: u32,
    path: String,
    bytes: u64,
    removable: u64,
    user_data: u64,
    virtual_disk: u64,
    removable_reasons: Vec<(String, u64)>,
    in_install_dir: bool,
    evidence: String,
}

#[derive(Serialize)]
pub struct UnclassifiedRow {
    node_id: u32,
    path: String,
    loose_files: bool,
    bytes: u64,
    files: u64,
    /// unix seconds; None when unknown
    modified: Option<i64>,
}

#[derive(Serialize)]
pub struct UnclassifiedView {
    items: Vec<UnclassifiedRow>,
    rest_count: usize,
    rest_bytes: u64,
}

#[derive(Serialize)]
#[cfg_attr(test, derive(Debug))]
pub struct Crumb {
    id: u32,
    name: String,
    allocated: u64,
}

#[derive(Serialize)]
pub struct NodeView {
    id: u32,
    name: String,
    is_dir: bool,
    logical: u64,
    allocated: u64,
    has_children: bool,
    kind: &'static str,
    system: Option<SystemView>,
    virtual_row: bool,
}

#[derive(Serialize)]
pub struct SystemView {
    label: String,
    note: String,
}

impl From<&SystemItem> for SystemView {
    fn from(i: &SystemItem) -> Self {
        Self { label: i.label.into(), note: i.note.into() }
    }
}

#[derive(Serialize)]
pub struct SuggestionRow {
    key: String,
    name: String,
    bytes: u64,
    counted: bool,
    recent: bool,
    node_id: u32,
    owner_id: Option<u32>,
    last_used_unix: Option<i64>,
    group: &'static str,
    reasons: Vec<(String, u64)>,
    tool: Option<String>,
    project: bool,
    idle_days: Option<u64>,
    lose: Option<String>,
    how: Option<String>,
    days: Option<u64>,
    source: Option<&'static str>,
    start_menu_only: bool,
    playtime_min: Option<u64>,
    relaunch: Option<&'static str>,
    never: bool,
    share: Option<f64>,
    deletable: bool,
    blocked: Option<String>,
}

#[derive(Serialize)]
pub struct UsageRow {
    source: &'static str,
    when: i64,
    why: String,
}

#[derive(Serialize, Clone)]
struct Progress {
    files: u64,
}

/// `used` is the percent basis: volume used space minus $MFT (which the walk never sees) when the scan root
/// is a volume root, else None. `finishing` is set once, after the walk, while the results are put together.
#[derive(Serialize, Clone)]
struct ScanProgress {
    files: u64,
    bytes: u64,
    used: Option<u64>,
    finishing: bool,
}

fn summarize(s: &Scan, a: &Attribution, inventory_warnings: usize, elevated: bool) -> ScanSummary {
    ScanSummary {
        root_id: Scan::ROOT,
        root_path: s.root_path.display().to_string(),
        total: s.volume.total,
        used: s.volume.used(),
        scanned: s.scanned_allocated(),
        unscannable: s.unscannable(),
        skipped_count: s.skipped.len(),
        finished_at: humantime::format_rfc3339_seconds(s.finished_at).to_string(),
        mft: s.mft,
        unexplained: s.unexplained(),
        is_volume_root: s.is_volume_root,
        elevated,
        unclassified: a.unclassified,
        unlinked: a.unlinked,
        inventory_warnings,
    }
}

fn owner_kind_str(k: OwnerKind) -> &'static str {
    match k {
        OwnerKind::Game => "game",
        OwnerKind::Program => "program",
        OwnerKind::DevCache => "devcache",
        OwnerKind::System => "system",
        OwnerKind::UserFiles => "userfiles",
        OwnerKind::Unlinked => "unlinked",
    }
}

fn unix_secs(t: SystemTime) -> Option<i64> {
    Some(t.duration_since(UNIX_EPOCH).ok()?.as_secs() as i64)
}

fn owner_rows(a: &Attribution, usage: &HashMap<OwnerId, OwnerUsage>) -> Vec<OwnerRow> {
    a.owners
        .iter()
        .map(|o: &Owner| {
            let u = usage.get(&o.id);
            let last = u.and_then(|u| u.last);
            OwnerRow {
            id: o.id,
            kind: owner_kind_str(o.kind),
            name: o.name.clone(),
            evidence: o.evidence.clone(),
            bytes: o.bytes,
            removable: o.removable,
            user_data: o.user_data,
            last_used: last.and_then(|(t, _)| unix_secs(t)),
            last_source: last.map(|(_, s)| s.label()),
            playtime_min: u.and_then(|u| u.playtime_min).or(o.playtime_min),
            shared_name: o.shared_name,
            }
        })
        .collect()
}

fn suggestion_rows(list: Vec<Suggestion>) -> Vec<SuggestionRow> {
    list.into_iter()
        .map(|s| {
            let mut r = SuggestionRow {
                key: s.key,
                name: s.name,
                bytes: s.bytes,
                counted: s.counted,
                recent: s.recent,
                last_used_unix: s.last_used.and_then(unix_secs),
                node_id: s.node,
                owner_id: s.owner,
                group: "",
                reasons: vec![],
                tool: None,
                project: false,
                idle_days: None,
                lose: None,
                how: None,
                days: None,
                source: None,
                start_menu_only: false,
                playtime_min: None,
                relaunch: None,
                never: false,
                share: None,
                deletable: false,
                blocked: None,
            };
            match s.kind {
                SuggestKind::Removable { reasons } => {
                    r.group = "removable";
                    r.reasons = reasons.into_iter().map(|(n, b)| (n.to_string(), b)).collect();
                    r.deletable = true;
                }
                SuggestKind::Rebuildable { tool, project, idle_days, deletable, blocked } => {
                    r.group = "rebuildable";
                    (r.deletable, r.blocked) = (deletable, blocked.map(String::from));
                    (r.tool, r.project, r.idle_days) = (Some(tool.into()), project, idle_days);
                }
                SuggestKind::Setting { label: _, lose, how } => {
                    r.group = "setting";
                    (r.lose, r.how) = (Some(lose.into()), Some(how.into()));
                }
                SuggestKind::Stale { days, source, start_menu_only, playtime_min, relaunch, never } => {
                    r.group = "stale";
                    (r.days, r.source, r.start_menu_only) = (days, source.map(|s| s.label()), start_menu_only);
                    (r.playtime_min, r.relaunch, r.never) = (playtime_min, relaunch, never);
                }
                SuggestKind::Unknown => r.group = "unknown",
                SuggestKind::Notice { share, days, source } => {
                    r.group = "notice";
                    (r.share, r.days, r.source) = (Some(share), Some(days), Some(source.label()));
                }
                SuggestKind::Other { days, source } => {
                    r.group = "other";
                    (r.days, r.source) = (days, source.map(|s| s.label()));
                }
            }
            r
        })
        .collect()
}

fn usage_rows(usage: &HashMap<OwnerId, OwnerUsage>, id: u32) -> Vec<UsageRow> {
    let mut rows: Vec<UsageRow> = usage
        .get(&id)
        .map(|u| u.records.iter().filter_map(|r| Some(UsageRow { source: r.source.label(), when: unix_secs(r.when)?, why: r.why.clone() })).collect())
        .unwrap_or_default();
    rows.sort_by(|a, b| b.when.cmp(&a.when));
    rows
}

fn location_rows(s: &Scan, a: &Attribution, id: u32) -> Result<Vec<LocationRow>, String> {
    let o = a.owners.get(id as usize).ok_or("잘못된 소유자 ID입니다")?;
    Ok(o.locations
        .iter()
        .map(|l| LocationRow {
            node_id: l.node,
            path: s.path_of(l.node).display().to_string(),
            bytes: l.bytes,
            removable: l.removable,
            user_data: l.user_data,
            virtual_disk: l.virtual_disk,
            removable_reasons: l.removable_reasons.iter().map(|(r, b)| (r.to_string(), *b)).collect(),
            in_install_dir: l.in_install_dir,
            evidence: l.evidence.clone(),
        })
        .collect())
}

/// Root-first crumbs down to `id`; the root crumb is named by the scan root path, like the UI does.
fn ancestors(s: &Scan, id: NodeId) -> Result<Vec<Crumb>, String> {
    if id as usize >= s.nodes.len() {
        return Err("잘못된 노드 ID입니다".into());
    }
    let mut out = Vec::new();
    let mut cur = Some(id);
    while let Some(c) = cur {
        let n = &s.nodes[c as usize];
        let name = if c == Scan::ROOT { s.root_path.display().to_string() } else { n.name.to_string() };
        out.push(Crumb { id: c, name, allocated: n.allocated });
        cur = n.parent;
    }
    out.reverse();
    Ok(out)
}

fn kind_str(k: NodeKind) -> &'static str {
    match k {
        NodeKind::File => "file",
        NodeKind::Dir => "dir",
        NodeKind::Link => "link",
        NodeKind::Denied => "denied",
    }
}

/// Appends the `$MFT` virtual row at the volume root (id == Scan::ROOT) when the MFT size is known.
fn with_mft_row(mut rows: Vec<NodeView>, mft: u64, is_root: bool) -> Vec<NodeView> {
    if is_root && mft > 0 {
        rows.push(NodeView {
            id: u32::MAX,
            name: "$MFT".into(),
            is_dir: false,
            logical: mft,
            allocated: mft,
            has_children: false,
            kind: "file",
            system: Some((&MFT_ITEM).into()),
            virtual_row: true,
        });
    }
    rows
}

/// Accepts `D`, `D:`, `D:\` (any case) and returns `D:\`.
fn normalize_drive(s: &str) -> Result<String, &'static str> {
    let b = s.as_bytes();
    let ok = matches!(b, [l] | [l, b':'] | [l, b':', b'\\'] if l.is_ascii_alphabetic());
    if ok {
        Ok(format!("{}:\\", (b[0] as char).to_ascii_uppercase()))
    } else {
        Err("드라이브 문자만 입력할 수 있습니다 (예: C:\\)")
    }
}

#[tauri::command]
async fn start_scan(
    root: String,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<ScanSummary, String> {
    let root = normalize_drive(&root)?;
    let _guard = state.try_begin()?;
    diag::log_line("scan", &format!("start root={root}"));
    let started = Instant::now();
    let result = tauri::async_runtime::spawn_blocking(move || {
        // (last emit, latest files, latest bytes)
        let last = Mutex::new((Instant::now() - Duration::from_secs(1), 0, 0));
        let root = PathBuf::from(root);
        let used = scan::is_volume_root(&root)
            .then(|| volume_info(&root).ok().map(|v| v.used().saturating_sub(mft_size(&root).unwrap_or(0))))
            .flatten();
        let s = scan::scan_progress(&root, &|files, bytes| {
            let mut l = last.lock().unwrap_or_else(|e| e.into_inner());
            (l.1, l.2) = (files, bytes);
            if l.0.elapsed() >= Duration::from_millis(100) {
                l.0 = Instant::now();
                let _ = app.emit("scan-progress", ScanProgress { files, bytes, used, finishing: false });
            }
        })
        .map_err(|e| e.to_string())?;
        // the throttle may have dropped the walk's final totals; send them with the post-walk state
        let (_, files, bytes) = *last.lock().unwrap_or_else(|e| e.into_inner());
        let _ = app.emit("scan-progress", ScanProgress { files, bytes, used, finishing: true });
        let vroot = volume_root(&root).map_err(|e| e.to_string())?;
        let inv = collect_inventory(&vroot);
        let a = attribute(&s, &inv, &Context::for_volume(&vroot));
        let mut warnings = inv.warnings.len();
        let mut usage_warnings = Vec::new();
        let usage = attach(&s, &a, &read_records(&mut usage_warnings), SystemTime::now());
        warnings += usage_warnings.len();
        Ok::<_, String>(((s, a), usage, warnings))
    })
    .await
    .map_err(|e| e.to_string())??;
    let (result, usage, warnings) = result;
    let summary = summarize(&result.0, &result.1, warnings, elevation::is_elevated());
    let files = result.0.nodes.iter().filter(|n| !n.is_dir).count();
    diag::log_line("scan", &format!(
        "end root={} seconds={:.1} files={files} unclassified={} unexplained={}",
        summary.root_path, started.elapsed().as_secs_f64(), summary.unclassified, summary.unexplained,
    ));
    let mut scan = state.scan.lock().unwrap();
    *state.usage.lock().unwrap() = usage;
    *scan = Some(result);
    state.reset_cleanup();
    Ok(summary)
}

#[tauri::command]
fn list_children(id: u32, state: State<'_, AppState>) -> Result<Vec<NodeView>, String> {
    let guard = state.scan.lock().unwrap();
    let (s, _) = guard.as_ref().ok_or("스캔 결과가 없습니다")?;
    if id as usize >= s.nodes.len() {
        return Err("잘못된 노드 ID입니다".into());
    }
    let rows = s
        .children_by_size(id)
        .into_iter()
        .map(|c| {
            let n = &s.nodes[c as usize];
            NodeView {
                id: c,
                name: n.name.to_string(),
                is_dir: n.is_dir,
                logical: n.logical,
                allocated: n.allocated,
                has_children: !n.children.is_empty(),
                kind: kind_str(n.kind),
                system: s.system_item(c).map(Into::into),
                virtual_row: false,
            }
        })
        .collect();
    Ok(with_mft_row(rows, s.mft, id == Scan::ROOT))
}

#[tauri::command]
fn list_owners(state: State<'_, AppState>) -> Result<Vec<OwnerRow>, String> {
    let guard = state.scan.lock().unwrap();
    let (_, a) = guard.as_ref().ok_or("스캔 결과가 없습니다")?;
    Ok(owner_rows(a, &state.usage.lock().unwrap()))
}

const UNCLASSIFIED_TOP: usize = 20;

fn unclassified_view(s: &Scan, a: &Attribution) -> UnclassifiedView {
    let (top, rest_count, rest_bytes) = top_items(&a.unclassified_items, UNCLASSIFIED_TOP);
    let items = top
        .iter()
        .map(|i| UnclassifiedRow {
            node_id: i.node,
            path: s.path_of(i.node).display().to_string(),
            loose_files: i.loose_files,
            bytes: i.bytes,
            files: i.files,
            modified: scan::filetime_to_system(i.modified).and_then(unix_secs),
        })
        .collect();
    UnclassifiedView { items, rest_count, rest_bytes }
}

#[tauri::command]
fn list_unclassified(state: State<'_, AppState>) -> Result<UnclassifiedView, String> {
    let guard = state.scan.lock().unwrap();
    let (s, a) = guard.as_ref().ok_or("스캔 결과가 없습니다")?;
    Ok(unclassified_view(s, a))
}

#[tauri::command]
fn owner_usage(id: u32, state: State<'_, AppState>) -> Result<Vec<UsageRow>, String> {
    let guard = state.scan.lock().unwrap();
    guard.as_ref().ok_or("스캔 결과가 없습니다")?;
    Ok(usage_rows(&state.usage.lock().unwrap(), id))
}

#[tauri::command]
fn owner_detail(id: u32, state: State<'_, AppState>) -> Result<Vec<LocationRow>, String> {
    let guard = state.scan.lock().unwrap();
    let (s, a) = guard.as_ref().ok_or("스캔 결과가 없습니다")?;
    location_rows(s, a, id)
}

#[tauri::command]
fn list_suggestions(state: State<'_, AppState>) -> Result<Vec<SuggestionRow>, String> {
    let guard = state.scan.lock().unwrap();
    let (s, a) = guard.as_ref().ok_or("스캔 결과가 없습니다")?;
    Ok(suggestion_rows(suggest(s, a, &state.usage.lock().unwrap(), SystemTime::now())))
}

#[tauri::command]
fn dismissed_keys(state: State<'_, AppState>) -> Vec<String> {
    let mut v: Vec<_> = state.dismissed.lock().unwrap().iter().cloned().collect();
    v.sort();
    v
}

#[tauri::command]
fn tour_done() -> bool {
    settings::settings_path().is_some_and(|p| matches!(settings::load_tour_done(&p), settings::Loaded::Ok(true)))
}

#[tauri::command]
fn set_tour_done(done: bool, state: State<'_, AppState>) -> Result<(), String> {
    let path = settings::settings_path().ok_or("저장 위치(%APPDATA%)를 찾을 수 없습니다")?;
    state.set_tour_done_at(&path, done).map_err(|e| e.to_string())
}

/// Ok(Some(notice)): applied in memory but not saved (settings file unreadable); the UI shows the notice.
#[tauri::command]
fn set_dismissed(key: String, dismissed: bool, state: State<'_, AppState>) -> Result<Option<String>, String> {
    let path = settings::dismissed_path().ok_or("저장 위치(%APPDATA%)를 찾을 수 없습니다")?;
    state.set_dismissed_at(&path, key, dismissed)
}

#[tauri::command]
fn ancestors_of(node_id: u32, state: State<'_, AppState>) -> Result<Vec<Crumb>, String> {
    let guard = state.scan.lock().unwrap();
    let (s, _) = guard.as_ref().ok_or("스캔 결과가 없습니다")?;
    ancestors(s, node_id)
}

#[tauri::command]
async fn relaunch_elevated(root: String, app: AppHandle, window: tauri::WebviewWindow) -> Result<(), String> {
    let root = normalize_drive(&root)?;
    let owner = window.hwnd().map_err(|e| e.to_string())?.0 as isize;
    tauri::async_runtime::spawn_blocking(move || elevation::relaunch_as_admin(&root, owner))
        .await
        .map_err(|e| e.to_string())??;
    app.exit(0);
    Ok(())
}

#[derive(Serialize)]
pub struct PlanItemView {
    key: String,
    name: String,
    group: &'static str,
    expected_bytes: u64,
    files: u64,
    dirs: u64,
    recent_days: Option<u64>,
    onedrive: bool,
    /// Roots of this item the plan refused.
    rejected: u32,
}

#[derive(Serialize)]
pub struct RejectedView {
    path: String,
    item_key: String,
    reason: &'static str,
}

#[derive(Serialize)]
pub struct PlanView {
    id: u64,
    items: Vec<PlanItemView>,
    expected_bytes: u64,
    rejected: Vec<RejectedView>,
}

#[derive(Serialize)]
pub struct ItemResultView {
    key: String,
    freed: u64,
    files_deleted: u64,
    left_dirs: u64,
    skipped_counts: SkipCounts,
}

#[derive(Serialize)]
pub struct SkippedView {
    path: String,
    reason: &'static str,
    detail: String,
}

#[derive(Serialize)]
pub struct ResultView {
    freed: u64,
    stopped: bool,
    items: Vec<ItemResultView>,
    /// At most `MAX_SKIPPED`.
    skipped: Vec<SkippedView>,
    log_error: Option<String>,
}

const MAX_SKIPPED: usize = 500;
const MAX_SAMPLE: usize = 20;

fn reason_str(r: SkipReason) -> &'static str {
    match r {
        SkipReason::InUse => "in_use",
        SkipReason::Denied => "denied",
        SkipReason::Link => "link",
        SkipReason::VirtualDisk => "virtual_disk",
        SkipReason::Other => "other",
    }
}

fn plan_view(id: u64, plan: &CleanupPlan) -> PlanView {
    PlanView {
        id,
        items: plan
            .items()
            .iter()
            .map(|i| PlanItemView {
                key: i.key.clone(),
                name: i.name.clone(),
                group: i.group,
                expected_bytes: i.expected_bytes,
                files: i.files,
                dirs: i.dirs,
                recent_days: i.recent_days,
                onedrive: i.onedrive,
                rejected: plan.rejected().iter().filter(|r| r.item_key == i.key).count() as u32,
            })
            .collect(),
        expected_bytes: plan.expected_bytes(),
        rejected: plan
            .rejected()
            .iter()
            .map(|r| RejectedView { path: r.path.display().to_string(), item_key: r.item_key.clone(), reason: r.reason })
            .collect(),
    }
}

/// After `execute`: builds the view and appends the log line. A log failure goes into `log_error`; the result is still returned.
fn finish(plan: &CleanupPlan, res: &CleanupResult, log_path: Option<&std::path::Path>, now: SystemTime) -> ResultView {
    let mut log_items = Vec::new();
    let mut items = Vec::new();
    let mut skipped = Vec::new();
    for r in &res.items {
        let mut c = SkipCounts::default();
        for s in &r.skipped {
            *match s.reason {
                SkipReason::InUse => &mut c.in_use,
                SkipReason::Denied => &mut c.denied,
                SkipReason::Link => &mut c.link,
                SkipReason::VirtualDisk => &mut c.virtual_disk,
                SkipReason::Other => &mut c.other,
            } += 1;
            if skipped.len() < MAX_SKIPPED {
                skipped.push(SkippedView { path: s.path.display().to_string(), reason: reason_str(s.reason), detail: s.detail.clone() });
            }
        }
        let pi = plan.items().iter().find(|i| i.key == r.key);
        log_items.push(LogItem {
            key: r.key.clone(),
            name: pi.map(|i| i.name.clone()).unwrap_or_default(),
            group: pi.map(|i| i.group.to_string()).unwrap_or_default(),
            roots: plan.roots().iter().filter(|x| x.item_key == r.key).map(|x| x.path.display().to_string()).collect(),
            files_deleted: r.files_deleted,
            left_dirs: r.left_dirs,
            freed: r.freed,
            skipped_by_reason: c.clone(),
            skipped_sample: r.skipped.iter().take(MAX_SAMPLE).map(|s| s.path.display().to_string()).collect(),
        });
        items.push(ItemResultView { key: r.key.clone(), freed: r.freed, files_deleted: r.files_deleted, left_dirs: r.left_dirs, skipped_counts: c });
    }
    let entry = LogEntry {
        at: humantime::format_rfc3339_seconds(now).to_string(),
        kind: "cleanup",
        app_version: env!("CARGO_PKG_VERSION").into(),
        stopped: res.stopped,
        items: log_items,
    };
    // the only place the prefix is added; the UI shows log_error as is
    let log_error = match log_path {
        Some(p) => actions_log::append(p, &entry).err().map(|e| e.to_string()),
        None => Some("저장 위치(%APPDATA%)를 찾을 수 없습니다".into()),
    }
    .map(|e| format!("실행 기록을 저장하지 못했습니다: {e}"));
    ResultView { freed: res.freed, stopped: res.stopped, items, skipped, log_error }
}

/// Only items that actually deleted something count as cleaned (others stay retryable).
fn mark_cleaned(cleaned: &mut HashMap<String, u64>, items: &[ItemResultView]) {
    for i in items.iter().filter(|i| i.files_deleted > 0) {
        *cleaned.entry(i.key.clone()).or_default() += i.freed;
    }
}

#[tauri::command]
fn plan_cleanup(keys: Vec<String>, state: State<'_, AppState>) -> Result<PlanView, String> {
    let guard = state.scan.lock().unwrap();
    let (s, a) = guard.as_ref().ok_or("스캔 결과가 없습니다")?;
    let all = suggest(s, a, &state.usage.lock().unwrap(), SystemTime::now());
    let dismissed = state.dismissed.lock().unwrap();
    let picks: Vec<&Suggestion> = all
        .iter()
        .filter(|g| matches!(g.kind, SuggestKind::Removable { .. } | SuggestKind::Rebuildable { .. }))
        .filter(|g| keys.contains(&g.key) && !dismissed.contains(&g.key))
        .collect();
    let plan = cleanup::plan(s, a, &picks, &cleanup::default_context(s));
    // reset here, not in run_cleanup: a 중지 click between run start and execute must not be lost
    state.cancel.store(false, Ordering::Relaxed);
    let id = state.plan_seq.fetch_add(1, Ordering::Relaxed) + 1;
    let view = plan_view(id, &plan);
    *state.pending_plan.lock().unwrap() = Some((id, plan));
    Ok(view)
}

#[tauri::command]
async fn run_cleanup(id: u64, app: AppHandle, state: State<'_, AppState>) -> Result<ResultView, String> {
    // Same guard as scans: no scan or second cleanup overlaps. Busy -> the plan stays pending.
    let _guard = state.begin_op("cleanup")?;
    let plan = state.take_plan(id)?;
    let cancel = state.cancel.clone();
    let view = tauri::async_runtime::spawn_blocking(move || {
        let res = cleanup::execute(&plan, &cancel, &|files| {
            let _ = app.emit("cleanup-progress", Progress { files });
        });
        finish(&plan, &res, settings::actions_log_path().as_deref(), SystemTime::now())
    })
    .await
    .map_err(|e| e.to_string())?;
    mark_cleaned(&mut state.cleaned.lock().unwrap(), &view.items);
    Ok(view)
}

#[tauri::command]
fn cancel_cleanup(state: State<'_, AppState>) {
    state.cancel.store(true, Ordering::Relaxed);
}

#[tauri::command]
fn cleaned_items(state: State<'_, AppState>) -> HashMap<String, u64> {
    state.cleaned.lock().unwrap().clone()
}

#[tauri::command]
fn take_startup_scan(state: State<'_, AppState>) -> Option<String> {
    state.startup_scan.lock().unwrap().take()
}

/// UI-side command failures (the shared `invoke` in api.ts); never fails.
#[tauri::command]
fn log_ui_error(cmd: String, msg: String) {
    diag::log_line("error", &format!("{cmd}: {msg}"));
}

/// Plain data of one scan for the report: owner (kind, bytes), suggestion (group, key, bytes, counted), the UI's dismissed and
/// cleaned keys, 분류 안 됨 (path, bytes) largest first.
struct ReportScan<'a> {
    summary: &'a ScanSummary,
    owners: &'a [(&'static str, u64)],
    suggest: &'a [(&'a str, &'a str, u64, bool)],
    dismissed: &'a HashSet<String>,
    cleaned: &'a HashMap<String, u64>,
    unclassified: &'a [(String, u64)],
}

fn size(b: u64) -> String {
    const GB: f64 = (1u64 << 30) as f64;
    if b >= 1 << 30 { format!("{:.2} GB", b as f64 / GB) } else { format!("{:.1} MB", b as f64 / (1u64 << 20) as f64) }
}

/// (count, bytes) per key, keys in first-seen order.
fn tally<'a>(it: impl Iterator<Item = (&'a str, u64)>) -> Vec<(&'a str, usize, u64)> {
    let mut v: Vec<(&str, usize, u64)> = Vec::new();
    for (k, b) in it {
        match v.iter_mut().find(|e| e.0 == k) {
            Some(e) => (e.1, e.2) = (e.1 + 1, e.2 + b),
            None => v.push((k, 1, b)),
        }
    }
    v
}

/// 주인별 group name for an owner kind, as in `ui/src/lib/owners.ts`; an unknown key is returned as is.
fn owner_label(kind: &str) -> &str {
    match kind {
        "game" => "게임",
        "system" => "시스템",
        "devcache" => "개발 캐시",
        "program" => "프로그램",
        "userfiles" => "사용자 파일",
        "unlinked" => "연결되지 않은 앱 데이터",
        k => k,
    }
}

/// 정리 제안 group name, as in `ui/src/lib/suggest.ts`; an unknown key is returned as is.
fn suggest_label(group: &str) -> &str {
    match group {
        "removable" => "바로 지워도 되는 것",
        "rebuildable" => "다시 만들 수 있는 것",
        "setting" => "Windows 설정으로 줄이기",
        "stale" => "오래 안 쓴 게임·프로그램",
        "notice" => "크기 알림",
        "unknown" => "사용 기록 확인 불가",
        g => g,
    }
}

/// The [문제 알리기] text (spec 4.5 order); app = (version, Windows build, elevated). All of it goes through `mask`.
fn report_text_of(m: &diag::Masker, app: (&str, &str, bool), scan: Option<ReportScan>, errors: &[String]) -> String {
    use std::fmt::Write;
    let mut t = String::new();
    let (version, build, elevated) = app;
    let _ = writeln!(t, "disk-god {version} · Windows 빌드 {build} · 관리자 {}", if elevated { "예" } else { "아니오" });
    if let Some(r) = scan {
        let s = r.summary;
        let _ = writeln!(t, "스캔 대상 {} · {}", s.root_path, s.finished_at);
        // the summary's number, as suggestState.total: counted rows (recent caches included, blocked ones not) of the UI's
        // groups, minus dismissed and cleaned keys (`other` is not a UI group; `notice` only on a volume root)
        let in_total = |&&(g, k, _, counted): &&(&str, &str, u64, bool)| {
            counted && g != "other" && (s.is_volume_root || g != "notice") && !r.dismissed.contains(k) && !r.cleaned.contains_key(k)
        };
        let reclaim: u64 = r.suggest.iter().filter(in_total).map(|x| x.2).sum();
        let _ = writeln!(t, "\n[요약]\n사용 {}\n되찾을 수 있음 {}\n원인 불명 {}\n분류 안 됨 {}\n연결 안 됨 {}",
            size(s.used), size(reclaim), size(s.unexplained), size(s.unclassified), size(s.unlinked));
        let _ = writeln!(t, "\n[주인별]");
        for (k, n, b) in tally(r.owners.iter().map(|o| (o.0, o.1))) {
            let _ = writeln!(t, "{} {n}개 {}", owner_label(k), size(b));
        }
        // the UI's group heads: every listed row, minus dismissed and cleaned keys; notice shows no size
        let _ = writeln!(t, "\n[정리 제안] (묶음 크기는 목록의 합 · 되찾을 수 있음에는 일부만 들어감)");
        let listed = |x: &&(&str, &str, u64, bool)| x.0 != "other" && (s.is_volume_root || x.0 != "notice") && !r.dismissed.contains(x.1) && !r.cleaned.contains_key(x.1);
        for (k, n, b) in tally(r.suggest.iter().filter(listed).map(|x| (x.0, x.2))) {
            let label = suggest_label(k);
            let _ = if k == "notice" { writeln!(t, "{label} {n}개") } else { writeln!(t, "{label} {n}개 {}", size(b)) };
        }
        let _ = writeln!(t, "\n[분류 안 됨 상위 10]");
        for (p, b) in r.unclassified.iter().take(10) {
            let _ = writeln!(t, "{p} {}", size(*b));
        }
    }
    let _ = writeln!(t, "\n[최근 오류]");
    if errors.is_empty() {
        let _ = writeln!(t, "(없음)");
    }
    for e in errors {
        let _ = writeln!(t, "{e}");
    }
    diag::mask(m, &t)
}

#[tauri::command]
fn report_text(state: State<'_, AppState>) -> String {
    let build = disk_god_core::attribution::inventory::windows_build();
    let app = (env!("CARGO_PKG_VERSION"), build.as_deref().unwrap_or("?"), elevation::is_elevated());
    let errors = diag::recent_errors(20);
    let guard = state.scan.lock().unwrap();
    let Some((s, a)) = guard.as_ref() else { return report_text_of(diag::masker(), app, None, &errors) };
    let summary = summarize(s, a, 0, app.2);
    let owners: Vec<_> = a.owners.iter().map(|o| (owner_kind_str(o.kind), o.bytes)).collect();
    // ponytail: idle-day thresholds are re-evaluated now, not at the UI's last listing; a row crossing one mid-session can differ
    let rows = suggestion_rows(suggest(s, a, &state.usage.lock().unwrap(), SystemTime::now()));
    let suggest: Vec<_> = rows.iter().map(|r| (r.group, r.key.as_str(), r.bytes, r.counted)).collect();
    let (top, _, _) = top_items(&a.unclassified_items, 10);
    let unclassified: Vec<_> = top.iter().map(|i| (s.path_of(i.node).display().to_string(), i.bytes)).collect();
    let (dismissed, cleaned) = (state.dismissed.lock().unwrap().clone(), state.cleaned.lock().unwrap().clone());
    report_text_of(diag::masker(), app, Some(ReportScan { summary: &summary, owners: &owners, suggest: &suggest, dismissed: &dismissed, cleaned: &cleaned, unclassified: &unclassified }), &errors)
}

/// Opens `%APPDATA%\disk-god` (disk-god.log, actions.log, settings) in Explorer.
#[tauri::command]
fn open_log_folder() -> Result<(), String> {
    let d = diag::log_dir().ok_or("저장 위치(%APPDATA%)를 찾을 수 없습니다")?;
    let _ = std::fs::create_dir_all(&d);
    std::process::Command::new("explorer").arg(&d).spawn().map(|_| ()).map_err(|e| e.to_string())
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    diag::install_panic_hook();
    tauri::Builder::default()
        .manage(AppState::default())
        .setup(|app| {
            diag::log_line("start", &format!(
                "version={} build={} elevated={}",
                env!("CARGO_PKG_VERSION"),
                disk_god_core::attribution::inventory::windows_build().as_deref().unwrap_or("?"),
                elevation::is_elevated(),
            ));
            let args: Vec<String> = std::env::args().collect();
            *app.state::<AppState>().startup_scan.lock().unwrap() = elevation::parse_startup_scan(&args);
            if elevation::is_elevated() {
                if let Some(w) = app.get_webview_window("main") {
                    let _ = w.set_title("disk-god (관리자 모드)");
                }
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![log_ui_error, report_text, open_log_folder, start_scan, list_children, list_owners, list_unclassified, owner_detail, owner_usage, list_suggestions, dismissed_keys, set_dismissed, tour_done, set_tour_done, ancestors_of, relaunch_elevated, take_startup_scan, plan_cleanup, run_cleanup, cancel_cleanup, cleaned_items, uninstall_cmds::uninstall_preview, uninstall_cmds::run_uninstall, uninstall_cmds::stop_waiting, uninstall_cmds::recheck_uninstall, uninstall_cmds::list_backups, uninstall_cmds::restore_preview, uninstall_cmds::run_restore, uninstall_cmds::open_backup_folder])
        .run(tauri::generate_context!())
        .expect("error while running disk-god");
}

#[cfg(test)]
mod tests {
    use super::*;
    use disk_god_core::attribution::Location;

    fn row(id: u32) -> NodeView {
        NodeView { id, name: "x".into(), is_dir: false, logical: 1, allocated: 1, has_children: false, kind: "file", system: None, virtual_row: false }
    }

    #[test]
    fn summary_hides_unexplained_for_non_root() {
        let d = std::env::temp_dir().join(format!("dg-t3-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("a.txt"), b"hi").unwrap();
        let s = scan::scan(&d, &|_| {}).unwrap();
        let _ = std::fs::remove_dir_all(&d);
        let sum = summarize(&s, &Attribution { owners: vec![], unclassified: 0, unlinked: 0, unclassified_items: vec![] }, 2, false);
        assert!(!sum.is_volume_root);
        assert_eq!(sum.unexplained, 0);
        assert_eq!(sum.mft, 0);
        assert!(!sum.elevated);
        assert_eq!(sum.inventory_warnings, 2);
    }

    fn unclassified_scan(dirs: u64, modified: u64) -> (Scan, Attribution) {
        use disk_god_core::attribution::unclassified_items;
        use disk_god_core::scan::Node;
        let nd = |parent, kind, allocated, modified| Node { name: "n".into(), parent: Some(parent), is_dir: kind == NodeKind::Dir, kind, logical: 0, allocated, modified, children: vec![] };
        let mut nodes = vec![Node { name: "".into(), parent: None, is_dir: true, kind: NodeKind::Dir, logical: 0, allocated: 0, modified: 0, children: vec![] }];
        nodes.push(nd(0, NodeKind::Dir, 0, 0)); // 1: owned dir
        nodes.push(nd(1, NodeKind::File, 10, 0)); // 2: owned file
        for d in 0..dirs {
            nodes.push(nd(0, NodeKind::Dir, 0, 0));
            let dir = nodes.len() as u32 - 1;
            nodes.push(nd(dir, NodeKind::File, 100 + d, modified));
        }
        for i in (1..nodes.len()).rev() {
            let (p, b) = (nodes[i].parent.unwrap() as usize, nodes[i].allocated);
            nodes[p].allocated += b;
            let id = i as u32;
            nodes[p].children.push(id);
        }
        let s = Scan {
            nodes,
            skipped: vec![],
            volume: disk_god_core::volume::VolumeInfo { total: 0, free: 0, cluster_size: 4096 },
            root_path: PathBuf::from("C:\\"),
            finished_at: SystemTime::now(),
            mft: 0,
            is_volume_root: true,
        };
        let owners = vec![owner(0, OwnerKind::Game, None)];
        let items = unclassified_items(&s, &owners);
        let unclassified = items.iter().map(|i| i.bytes).sum();
        (s, Attribution { owners, unclassified, unlinked: 0, unclassified_items: items })
    }

    #[test]
    fn unclassified_view_totals_match() {
        let (s, a) = unclassified_scan(22, 0);
        let v = unclassified_view(&s, &a);
        assert_eq!(v.items.len(), 20);
        assert_eq!(v.rest_count, 2);
        assert_eq!(v.items.iter().map(|i| i.bytes).sum::<u64>() + v.rest_bytes, a.unclassified);
        assert_eq!(a.unclassified, summarize(&s, &a, 0, false).unclassified);
    }

    #[test]
    fn unclassified_view_unknown_mtime_is_none() {
        let (s, a) = unclassified_scan(1, 0);
        assert_eq!(unclassified_view(&s, &a).items[0].modified, None);
        let (s, a) = unclassified_scan(1, 133_000_000_000_000_000);
        assert!(unclassified_view(&s, &a).items[0].modified.is_some());
    }

    /// Real `attribute()` over a hand-built C:\ tree: the 분류 안 됨 group total must equal the summary number.
    #[test]
    fn unclassified_group_total_matches_summary_end_to_end() {
        use disk_god_core::attribution::inventory::Inventory;
        use disk_god_core::scan::Node;
        let mut nodes = vec![Node { name: "".into(), parent: None, is_dir: true, kind: NodeKind::Dir, logical: 0, allocated: 0, modified: 0, children: vec![] }];
        // Adds `path` (parents created as Dirs) with the given kind and own size.
        let mut put = |path: &str, kind: NodeKind, allocated: u64| {
            let mut cur = 0u32;
            let parts: Vec<&str> = path.split('\\').collect();
            for (i, part) in parts.iter().enumerate() {
                let last = i + 1 == parts.len();
                let found = nodes[cur as usize].children.iter().copied().find(|&c| &*nodes[c as usize].name == *part);
                cur = match found {
                    Some(c) => c,
                    None => {
                        let k = if last { kind } else { NodeKind::Dir };
                        let size = if last { allocated } else { 0 };
                        nodes.push(Node { name: (*part).into(), parent: Some(cur), is_dir: k == NodeKind::Dir, kind: k, logical: size, allocated: size, modified: 0, children: vec![] });
                        let id = nodes.len() as u32 - 1;
                        nodes[cur as usize].children.push(id);
                        id
                    }
                };
            }
        };
        put(r"Users\u\Documents\proj\node_modules\x.js", NodeKind::File, 5000); // dev cache nested in user files
        put(r"Users\u\Documents\a.txt", NodeKind::File, 2000);
        put(r"Program Files\Foo\foo.exe", NodeKind::File, 4000);
        put(r"Users\u\stuff\f.bin", NodeKind::File, 3000); // unowned dir...
        put(r"Users\u\stuff\locked", NodeKind::Denied, 0); // ...with a Denied and a Link child
        put(r"Users\u\stuff\jump", NodeKind::Link, 0);
        put(r"Users\u\loose.txt", NodeKind::File, 100);
        put(r"Users\u\empty.txt", NodeKind::File, 0);
        put(r"pagefile-ish.bin", NodeKind::File, 50); // loose file at the root
        for i in 0..22 {
            put(&format!(r"Data{i:02}\d.bin"), NodeKind::File, 10 + i); // enough items for a remainder line
        }
        for i in (1..nodes.len()).rev() {
            let (p, b) = (nodes[i].parent.unwrap() as usize, nodes[i].allocated);
            nodes[p].allocated += b;
        }
        let root = PathBuf::from("C:\\");
        let s = Scan {
            nodes,
            skipped: vec![],
            volume: disk_god_core::volume::VolumeInfo { total: 0, free: 0, cluster_size: 4096 },
            root_path: root.clone(),
            finished_at: SystemTime::now(),
            mft: 0,
            is_volume_root: true,
        };
        let ctx = Context { volume_root: root.clone(), user_profiles: vec![root.join(r"Users\u")], program_dirs: vec![root.join("Program Files")], documents: None, saved_games: None };
        let a = attribute(&s, &Inventory { apps: vec![], warnings: vec![] }, &ctx);

        let kinds: Vec<OwnerKind> = a.owners.iter().map(|o| o.kind).collect();
        assert!(kinds.contains(&OwnerKind::DevCache) && kinds.contains(&OwnerKind::UserFiles), "nested owners expected: {kinds:?}");
        let v = unclassified_view(&s, &a);
        assert!(v.items.iter().any(|i| i.loose_files) && v.items.iter().any(|i| !i.loose_files));
        assert_eq!(v.items.len(), 20);
        assert!(v.rest_count > 0);
        let group: u64 = v.items.iter().map(|i| i.bytes).sum::<u64>() + v.rest_bytes;
        assert!(group > 0);
        assert_eq!(group, a.unclassified);
        assert_eq!(group, summarize(&s, &a, 0, false).unclassified);
        assert_eq!(group, s.scanned_allocated() - a.owners.iter().map(|o| o.bytes).sum::<u64>());
    }

    #[test]
    fn mft_virtual_row_only_at_root() {
        let r = with_mft_row(vec![row(1)], 100, true);
        let last = r.last().unwrap();
        assert!(last.virtual_row && last.id == u32::MAX && last.allocated == 100 && last.system.is_some());
        assert_eq!(with_mft_row(vec![row(1)], 100, false).len(), 1);
        assert_eq!(with_mft_row(vec![row(1)], 0, true).len(), 1);
    }

    fn owner(id: u32, kind: OwnerKind, last_played: Option<std::time::SystemTime>) -> Owner {
        let loc = Location {
            node: 2,
            bytes: 10,
            removable: 4,
            user_data: 1,
            virtual_disk: 0,
            removable_reasons: vec![("캐시", 4)],
            removable_roots: vec![],
            user_data_roots: vec![],
            in_install_dir: true,
            evidence: "e".into(),
            backup_whole: false,
        };
        Owner { id, kind, name: "n".into(), evidence: "ev".into(), bytes: 10, removable: 4, user_data: 1, last_played, app_source: None, steam_appid: None, playtime_min: None, uninstall: None, uninstall_key: None, locations: vec![loc], shared_name: false, key: String::new(), dev_project: None, dev_tool: None }
    }

    #[test]
    fn owner_rows_carry_last_used_seconds_and_source() {
        use disk_god_core::usage::UsageSource;
        use std::time::{Duration, UNIX_EPOCH};
        let kinds = [OwnerKind::Game, OwnerKind::Program, OwnerKind::DevCache, OwnerKind::System, OwnerKind::UserFiles, OwnerKind::Unlinked];
        let owners = kinds.iter().enumerate().map(|(i, k)| owner(i as u32, *k, None)).collect();
        let a = Attribution { owners, unclassified: 0, unlinked: 0, unclassified_items: vec![] };
        let t = UNIX_EPOCH + Duration::from_secs(1_709_168_400);
        let mut usage = HashMap::new();
        usage.insert(0, OwnerUsage { last: Some((t, UsageSource::GameBar)), records: vec![], playtime_min: Some(90), steam_never: false });
        let rows = owner_rows(&a, &usage);
        let got: Vec<_> = rows.iter().map(|r| r.kind).collect();
        assert_eq!(got, ["game", "program", "devcache", "system", "userfiles", "unlinked"]);
        assert_eq!((rows[0].last_used, rows[0].last_source, rows[0].playtime_min), (Some(1_709_168_400), Some("게임 바"), Some(90)));
        assert_eq!((rows[1].last_used, rows[1].last_source, rows[1].playtime_min), (None, None, None));
    }

    #[test]
    fn usage_rows_sorted_newest_first() {
        use disk_god_core::usage::{UsageRecord, UsageSource};
        use std::time::{Duration, UNIX_EPOCH};
        let rec = |secs, source, why: &str| UsageRecord { source, when: UNIX_EPOCH + Duration::from_secs(secs), why: why.into() };
        let mut usage = HashMap::new();
        usage.insert(3, OwnerUsage { last: None, records: vec![rec(100, UsageSource::StartMenu, "a"), rec(300, UsageSource::Steam, "b"), rec(200, UsageSource::GameBar, "c")], playtime_min: None, steam_never: false });
        let rows = usage_rows(&usage, 3);
        let got: Vec<_> = rows.iter().map(|r| (r.when, r.source, r.why.as_str())).collect();
        assert_eq!(got, [(300, "Steam", "b"), (200, "게임 바", "c"), (100, "시작 메뉴", "a")]);
        assert!(usage_rows(&usage, 4).is_empty());
    }

    #[test]
    fn location_rows_follow_owner_order_and_id_range() {
        let a = Attribution { owners: vec![owner(0, OwnerKind::Game, None)], unclassified: 0, unlinked: 0, unclassified_items: vec![] };
        let d = std::env::temp_dir().join(format!("dg-t5a-{}", std::process::id()));
        std::fs::create_dir_all(d.join("sub")).unwrap();
        std::fs::write(d.join("sub").join("a.txt"), b"hi").unwrap();
        let s = scan::scan(&d, &|_| {}).unwrap();
        let _ = std::fs::remove_dir_all(&d);
        let rows = location_rows(&s, &a, 0).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!((rows[0].node_id, rows[0].bytes, rows[0].removable, rows[0].user_data), (2, 10, 4, 1));
        assert_eq!(rows[0].removable_reasons, vec![("캐시".to_string(), 4)]);
        assert!(location_rows(&s, &a, 1).is_err());
    }

    #[test]
    fn ancestors_root_first_and_range() {
        let d = std::env::temp_dir().join(format!("dg-t5b-{}", std::process::id()));
        std::fs::create_dir_all(d.join("sub")).unwrap();
        std::fs::write(d.join("sub").join("a.txt"), b"hi").unwrap();
        let s = scan::scan(&d, &|_| {}).unwrap();
        let _ = std::fs::remove_dir_all(&d);
        let sub = s.nodes[Scan::ROOT as usize].children[0];
        let file = s.nodes[sub as usize].children[0];
        let c = ancestors(&s, file).unwrap();
        let names: Vec<_> = c.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(names, [s.root_path.display().to_string().as_str(), "sub", "a.txt"]);
        assert_eq!(c[0].id, Scan::ROOT);
        assert_eq!(ancestors(&s, Scan::ROOT).unwrap().len(), 1);
        assert_eq!(ancestors(&s, 9999).unwrap_err(), "잘못된 노드 ID입니다");
    }

    #[test]
    fn suggestion_rows_map_groups() {
        use disk_god_core::suggest::{SuggestKind, Suggestion};
        let mk = |key: &str, owner, kind| Suggestion { key: key.into(), name: "n".into(), bytes: 5, counted: true, recent: false, node: 7, owner, kind, roots: vec![], last_used: None };
        let rows = suggestion_rows(vec![
            mk("a", Some(1), SuggestKind::Removable { reasons: vec![("캐시", 5)] }),
            mk("b", None, SuggestKind::Rebuildable { tool: "npm", project: true, idle_days: Some(30), deletable: true, blocked: None }),
            mk("c", None, SuggestKind::Setting { label: "l", lose: "x", how: "h" }),
        ]);
        let g: Vec<_> = rows.iter().map(|r| r.group).collect();
        assert_eq!(g, ["removable", "rebuildable", "setting"]);
        assert_eq!((rows[0].node_id, rows[0].owner_id, rows[0].bytes, rows[0].counted), (7, Some(1), 5, true));
        assert_eq!(rows[0].reasons, vec![("캐시".to_string(), 5)]);
        assert_eq!((rows[1].tool.as_deref(), rows[1].project, rows[1].idle_days), (Some("npm"), true, Some(30)));
        assert_eq!((rows[2].lose.as_deref(), rows[2].how.as_deref()), (Some("x"), Some("h")));
        assert!(rows[0].tool.is_none() && rows[2].reasons.is_empty());
    }

    #[test]
    fn suggestion_rows_map_new_groups() {
        use disk_god_core::suggest::{SuggestKind, Suggestion};
        use disk_god_core::usage::UsageSource;
        let mk = |kind| Suggestion { key: "k".into(), name: "n".into(), bytes: 5, counted: false, recent: false, node: 7, owner: Some(1), kind, roots: vec![], last_used: None };
        let rows = suggestion_rows(vec![
            mk(SuggestKind::Stale { days: Some(120), source: Some(UsageSource::StartMenu), start_menu_only: true, playtime_min: Some(60), relaunch: Some("Steam"), never: false }),
            mk(SuggestKind::Stale { days: None, source: None, start_menu_only: false, playtime_min: None, relaunch: None, never: true }),
            mk(SuggestKind::Unknown),
            mk(SuggestKind::Notice { share: 0.25, days: 3, source: UsageSource::Steam }),
            mk(SuggestKind::Other { days: Some(4), source: Some(UsageSource::Steam) }),
        ]);
        let g: Vec<_> = rows.iter().map(|r| r.group).collect();
        assert_eq!(g, ["stale", "stale", "unknown", "notice", "other"]);
        assert_eq!((rows[4].days, rows[4].source, rows[4].counted), (Some(4), Some("Steam"), false));
        let r = &rows[0];
        assert_eq!((r.days, r.source, r.start_menu_only, r.playtime_min, r.relaunch, r.never), (Some(120), Some("시작 메뉴"), true, Some(60), Some("Steam"), false));
        assert!(rows[1].never && rows[1].days.is_none() && rows[1].source.is_none());
        assert!(rows[2].share.is_none() && !rows[2].never);
        assert_eq!((rows[3].share, rows[3].days, rows[3].source), (Some(0.25), Some(3), Some("Steam")));
    }

    #[test]
    fn plan_view_counts() {
        use disk_god_core::cleanup::CleanupContext;
        let d = std::env::temp_dir().join(format!("dg-t4-pv-{}", std::process::id()));
        std::fs::create_dir_all(d.join("loc")).unwrap();
        std::fs::write(d.join("loc").join("a.txt"), b"hi").unwrap();
        std::fs::write(d.join("loc").join("b.txt"), b"hi").unwrap();
        let s = scan::scan(&d, &|_| {}).unwrap();
        let loc = s.nodes[Scan::ROOT as usize].children[0];
        let files = s.nodes[loc as usize].children.clone();
        let mut o = owner(0, OwnerKind::DevCache, None);
        o.locations[0].node = loc;
        let a = Attribution { owners: vec![o], unclassified: 0, unlinked: 0, unclassified_items: vec![] };
        let sg = Suggestion {
            key: "k".into(),
            name: "n".into(),
            bytes: 5,
            counted: true,
            recent: false,
            node: loc,
            owner: Some(0),
            kind: SuggestKind::Rebuildable { tool: "npm", project: false, idle_days: None, deletable: true, blocked: None },
            roots: vec![files[0], files[1], 9999], // 9999: not a node of this scan -> rejected
            last_used: None,
        };
        let ctx = CleanupContext { volume_root: d.clone(), current_profile: d.join("profile"), all_profiles: vec![], onedrive_roots: vec![], documents: None, saved_games: None };
        let p = cleanup::plan(&s, &a, &[&sg], &ctx); // plan only; never executed
        let v = plan_view(7, &p);
        let _ = std::fs::remove_dir_all(&d);
        assert_eq!((v.id, v.items.len(), v.rejected.len()), (7, 1, 1));
        assert_eq!((v.items[0].rejected, v.items[0].group, v.items[0].files), (1, "rebuildable", 2));
        assert_eq!(v.expected_bytes, p.expected_bytes());
        assert_eq!((v.rejected[0].item_key.as_str(), v.rejected[0].path.as_str()), ("k", ""));
    }

    #[test]
    fn log_error_does_not_fail_result() {
        use disk_god_core::cleanup::{execute, CleanupContext};
        use std::sync::atomic::AtomicBool;
        let d = std::env::temp_dir().join(format!("dg-t4-le-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let s = scan::scan(&d, &|_| {}).unwrap();
        let ctx = CleanupContext { volume_root: d.clone(), current_profile: d.clone(), all_profiles: vec![], onedrive_roots: vec![], documents: None, saved_games: None };
        let p = cleanup::plan(&s, &Attribution { owners: vec![], unclassified: 0, unlinked: 0, unclassified_items: vec![] }, &[], &ctx);
        let res = execute(&p, &AtomicBool::new(false), &|_| {}); // empty plan: deletes nothing
        // the "log directory" is a regular file, so create_dir_all fails
        let blocker = d.join("blocker");
        std::fs::write(&blocker, b"x").unwrap();
        let bad = blocker.join("actions.log");
        let v = finish(&p, &res, Some(&bad), SystemTime::now());
        // the one place the prefix is added (the UI shows log_error as is)
        const PRE: &str = "실행 기록을 저장하지 못했습니다: ";
        let e = v.log_error.clone().unwrap();
        assert!(e.starts_with(PRE) && e.matches(PRE).count() == 1, "{e}");
        let e = finish(&p, &res, None, SystemTime::now()).log_error.unwrap();
        assert!(e.starts_with(PRE) && e.matches(PRE).count() == 1, "{e}");
        assert_eq!((v.freed, v.stopped, v.items.len()), (0, false, 0));
        let good = d.join("ok").join("actions.log");
        assert!(finish(&p, &res, Some(&good), SystemTime::now()).log_error.is_none());
        assert_eq!(std::fs::read_to_string(&good).unwrap().lines().count(), 1);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn cleaned_marks_only_items_that_deleted() {
        let mk = |key: &str, freed, files_deleted| ItemResultView { key: key.into(), freed, files_deleted, left_dirs: 0, skipped_counts: SkipCounts::default() };
        let mut c = HashMap::new();
        mark_cleaned(&mut c, &[mk("a", 10, 2), mk("b", 0, 0)]);
        mark_cleaned(&mut c, &[mk("a", 5, 1)]);
        assert_eq!(c.get("a"), Some(&15));
        assert!(!c.contains_key("b"));
    }

    #[test]
    fn finish_maps_skips_log_and_totals() {
        use cleanup::{CleanupContext, ItemResult, Skipped};
        let d = std::env::temp_dir().join(format!("dg-t4-fin-{}", std::process::id()));
        std::fs::create_dir_all(d.join("loc")).unwrap();
        std::fs::write(d.join("loc").join("a.txt"), b"hi").unwrap();
        std::fs::write(d.join("loc").join("b.txt"), b"hi").unwrap();
        let s = scan::scan(&d, &|_| {}).unwrap();
        let loc = s.nodes[Scan::ROOT as usize].children[0];
        let files = s.nodes[loc as usize].children.clone();
        let mut o = owner(0, OwnerKind::DevCache, None);
        o.locations[0].node = loc;
        let a = Attribution { owners: vec![o], unclassified: 0, unlinked: 0, unclassified_items: vec![] };
        let mk = |key: &str, name: &str, root| Suggestion {
            key: key.into(),
            name: name.into(),
            bytes: 5,
            counted: true,
            recent: false,
            node: loc,
            owner: Some(0),
            kind: SuggestKind::Rebuildable { tool: "npm", project: false, idle_days: None, deletable: true, blocked: None },
            roots: vec![root],
            last_used: None,
        };
        let (s1, s2) = (mk("k1", "이름1", files[0]), mk("k2", "이름2", files[1]));
        let ctx = CleanupContext { volume_root: d.clone(), current_profile: d.join("profile"), all_profiles: vec![], onedrive_roots: vec![], documents: None, saved_games: None };
        let p = cleanup::plan(&s, &a, &[&s1, &s2], &ctx); // plan only; never executed
        assert_eq!(p.items().len(), 2);
        let sk = |i: usize, r| Skipped { path: PathBuf::from(format!("C:/t/{i}")), reason: r, detail: "d".into() };
        let reasons = [SkipReason::InUse, SkipReason::Denied, SkipReason::Link, SkipReason::VirtualDisk, SkipReason::Other];
        // k1: 600 skips cycling the 5 reasons (120 each); k2: 3 skips
        let skipped1: Vec<_> = (0..600).map(|i| sk(i, reasons[i % 5])).collect();
        let skipped2: Vec<_> = (0..3).map(|i| sk(1000 + i, SkipReason::Denied)).collect();
        let res = CleanupResult {
            items: vec![
                ItemResult { key: "k1".into(), freed: 100, files_deleted: 4, left_dirs: 2, skipped: skipped1 },
                ItemResult { key: "k2".into(), freed: 23, files_deleted: 1, left_dirs: 0, skipped: skipped2 },
            ],
            freed: 123,
            stopped: false,
        };
        let log = d.join("logs").join("actions.log");
        let v = finish(&p, &res, Some(&log), SystemTime::now());
        assert!(v.log_error.is_none());
        assert_eq!(v.freed, v.items.iter().map(|i| i.freed).sum::<u64>());
        assert_eq!(v.freed, 123);
        let c = &v.items[0].skipped_counts;
        assert_eq!((c.in_use, c.denied, c.link, c.virtual_disk, c.other), (120, 120, 120, 120, 120));
        assert_eq!(v.items[1].skipped_counts.denied, 3);
        assert_eq!(v.skipped.len(), 500);
        assert_eq!(v.skipped[0].reason, "in_use");
        let text = std::fs::read_to_string(&log).unwrap();
        assert_eq!(text.lines().count(), 1);
        let j: serde_json::Value = serde_json::from_str(text.lines().next().unwrap()).unwrap();
        assert_eq!(j["stopped"], false);
        assert_eq!(j["kind"], "cleanup");
        let its = j["items"].as_array().unwrap();
        for (n, (key, name)) in [("k1", "이름1"), ("k2", "이름2")].iter().enumerate() {
            assert_eq!((its[n]["key"].as_str(), its[n]["name"].as_str(), its[n]["group"].as_str()), (Some(*key), Some(*name), Some("rebuildable")));
            assert_eq!(its[n]["roots"].as_array().unwrap().len(), 1);
        }
        assert_eq!(its[0]["roots"][0].as_str().unwrap(), s.path_of(files[0]).display().to_string());
        assert_eq!(its[0]["skipped_sample"].as_array().unwrap().len(), 20);
        assert_eq!(its[1]["skipped_sample"].as_array().unwrap().len(), 3);
        assert_eq!((its[0]["left_dirs"].as_u64(), its[1]["left_dirs"].as_u64()), (Some(2), Some(0)));
        assert_eq!(v.items[0].left_dirs, 2);
        assert_eq!(its[0]["skipped_by_reason"]["link"], 120);
        assert_eq!(its[1]["skipped_by_reason"]["denied"], 3);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn normalizes_drive() {
        for ok in ["c", "C:", "c:\\", "C:\\"] {
            assert_eq!(normalize_drive(ok).unwrap(), "C:\\");
        }
        for bad in ["C:\\Users", "", "CC:", "1:"] {
            assert!(normalize_drive(bad).is_err());
        }
    }

    fn minsu() -> diag::Masker {
        diag::Masker { profile: Some(r"C:\Users\minsu".into()), onedrive: vec![r"C:\Users\minsu\OneDrive".into()], user: Some("minsu".into()), other_users: vec!["minsu".into(), "other".into()] }
    }

    #[test]
    fn report_text_masks_profile() {
        let sum = ScanSummary {
            root_id: 0, root_path: r"C:\Users\minsu".into(), total: 500 << 30, used: 300 << 30, scanned: 280 << 30, unscannable: 0, skipped_count: 0,
            finished_at: "2026-12-16T01:00:00Z".into(), mft: 0, unexplained: 20 << 30, is_volume_root: false, elevated: false,
            unclassified: 3 << 30, unlinked: 1 << 30, inventory_warnings: 0,
        };
        let owners = [("game", 10u64 << 30), ("game", 5 << 30), ("userfiles", 7 << 30)];
        let suggest = [("removable", "k1", 2u64 << 30, true), ("stale", "k2", 4 << 30, false)];
        let mut unclassified: Vec<(String, u64)> = vec![(r"D:\minsu\x".into(), 1 << 30), (r"C:\Users\minsu\OneDrive\문서\a".into(), 1 << 30)];
        unclassified.extend((0..12).map(|i| (format!(r"C:\Users\MINSU\Downloads\big{i}.iso"), 100 << 20)));
        let errors = [r#"2026-12-16T09:00:00 [error] start_scan: "C:\Users\minsu\a b" 거부"#.to_string()];
        let none = (HashSet::new(), HashMap::new());
        let scan = ReportScan { summary: &sum, owners: &owners, suggest: &suggest, dismissed: &none.0, cleaned: &none.1, unclassified: &unclassified };
        let t = report_text_of(&minsu(), ("0.7.0", "26300", false), Some(scan), &errors);
        assert!(!t.to_lowercase().contains("minsu"), "{t}");
        assert!(t.contains(r"%USERPROFILE%\Downloads\big0.iso"), "{t}");
        assert!(t.contains(r#""%USERPROFILE%\a b""#), "{t}");
        // sections in spec order, top 10 only
        let at = |k: &str| t.find(k).unwrap_or_else(|| panic!("{k} missing:\n{t}"));
        assert!(at("0.7.0") < at("[요약]") && at("[요약]") < at("[주인별]") && at("[주인별]") < at("[정리 제안]"));
        assert!(at("[정리 제안]") < at("[분류 안 됨 상위 10]") && at("[분류 안 됨 상위 10]") < at("[최근 오류]"));
        assert!(t.contains(r"D:\<user>\x") && t.contains(r"%OneDrive%\문서\a"), "{t}");
        assert!(t.contains("big7.iso") && !t.contains("big8.iso"), "{t}");
        assert!(t.contains("게임 2개 15.00 GB"), "{t}");
        assert!(t.contains("되찾을 수 있음 2.00 GB"), "{t}");
    }

    fn report_sum(root: &str) -> ScanSummary {
        ScanSummary {
            root_id: 0, root_path: root.into(), total: 0, used: 0, scanned: 0, unscannable: 0, skipped_count: 0,
            finished_at: "2026-12-16T01:00:00Z".into(), mft: 0, unexplained: 0, is_volume_root: true, elevated: false,
            unclassified: 0, unlinked: 0, inventory_warnings: 0,
        }
    }

    /// 되찾을 수 있음 is the UI's number: dismissed and cleaned keys, and `other` rows, are left out.
    #[test]
    fn report_reclaim_matches_ui_total() {
        let sum = report_sum(r"C:\");
        let suggest = [("removable", "a", 1u64 << 30, true), ("rebuildable", "hid", 4 << 30, true), ("removable", "done", 8 << 30, true), ("other", "o", 16 << 30, true), ("stale", "s", 2 << 30, false)];
        let dismissed: HashSet<String> = ["hid".to_string()].into();
        let cleaned: HashMap<String, u64> = [("done".to_string(), 8u64 << 30)].into();
        let scan = ReportScan { summary: &sum, owners: &[], suggest: &suggest, dismissed: &dismissed, cleaned: &cleaned, unclassified: &[] };
        let t = report_text_of(&minsu(), ("0.7.0", "1", false), Some(scan), &[]);
        assert!(t.contains("되찾을 수 있음 1.00 GB"), "{t}");
    }

    /// [정리 제안] sizes are the UI's group heads: every listed row (uncounted ones too), minus dismissed and cleaned keys;
    /// notice has no size, `other` is not a head.
    #[test]
    fn report_suggest_sizes_match_ui_heads() {
        let sum = report_sum(r"C:\");
        let suggest = [
            ("rebuildable", "old", 1u64 << 30, true), ("rebuildable", "recent", 2 << 30, true), ("rebuildable", "blocked", 4 << 30, false),
            ("rebuildable", "hid", 8 << 30, true), ("rebuildable", "done", 16 << 30, true), ("notice", "n", 32 << 30, false), ("other", "o", 64 << 30, false),
        ];
        let dismissed: HashSet<String> = ["hid".to_string()].into();
        let cleaned: HashMap<String, u64> = [("done".to_string(), 16u64 << 30)].into();
        let scan = ReportScan { summary: &sum, owners: &[], suggest: &suggest, dismissed: &dismissed, cleaned: &cleaned, unclassified: &[] };
        let t = report_text_of(&minsu(), ("0.7.0", "1", false), Some(scan), &[]);
        assert!(t.contains("되찾을 수 있음 3.00 GB"), "{t}");
        assert!(t.contains("다시 만들 수 있는 것 3개 7.00 GB") && t.contains("크기 알림 1개\n"), "{t}");
        assert!(!t.contains("other") && !t.contains("그 밖의 게임·프로그램"), "{t}");
    }

    /// The report's names are the UI's names; the UI sources are the reference.
    #[test]
    fn report_labels_match_ui() {
        let owners = include_str!("../../ui/src/lib/owners.ts");
        for k in ["game", "system", "devcache", "program", "userfiles", "unlinked"] {
            let line = format!(r#"kind: "{k}", label: "{}""#, owner_label(k));
            assert!(owners.contains(&line), "{line}");
        }
        let suggest = include_str!("../../ui/src/lib/suggest.ts");
        for g in ["removable", "rebuildable", "setting", "stale", "notice", "unknown"] {
            let line = format!(r#"["{g}", "{}"]"#, suggest_label(g));
            assert!(suggest.contains(&line), "{line}");
        }
    }

    /// A user-name folder right before a size or `·` is still masked (the D:\<name> layout).
    #[test]
    fn report_text_masks_user_root_folder() {
        let sum = report_sum(r"D:\minsu");
        let unclassified = [(r"D:\minsu".to_string(), 1u64 << 30), (r"D:\MINSU~1".to_string(), 2 << 30)];
        let none = (HashSet::new(), HashMap::new());
        let scan = ReportScan { summary: &sum, owners: &[], suggest: &[], dismissed: &none.0, cleaned: &none.1, unclassified: &unclassified };
        let t = report_text_of(&minsu(), ("0.7.0", "1", false), Some(scan), &[]);
        assert!(!t.to_lowercase().contains("minsu"), "{t}");
        assert!(t.contains(r"스캔 대상 D:\<user> · ") && t.contains(r"D:\<user> 1.00 GB") && t.contains(r"D:\<user> 2.00 GB"), "{t}");
    }

    /// A user name with a space (ours and another profile's) is masked in the report too.
    #[test]
    fn report_text_masks_names_with_spaces() {
        let k = diag::Masker { profile: Some(r"C:\Users\John Smith".into()), onedrive: vec![], user: Some("John Smith".into()), other_users: vec!["John Smith".into(), "Jane Doe".into()] };
        let sum = report_sum(r"D:\John Smith");
        let unclassified = [(r"D:\John Smith".to_string(), 1u64 << 30), (r"C:\Users\Jane Doe\big.iso".to_string(), 2 << 30)];
        let errors = [r#"2026-12-16T09:00:00 [error] start_scan: "C:\Users\Jane Doe\a" 거부"#.to_string()];
        let none = (HashSet::new(), HashMap::new());
        let scan = ReportScan { summary: &sum, owners: &[], suggest: &[], dismissed: &none.0, cleaned: &none.1, unclassified: &unclassified };
        let t = report_text_of(&k, ("0.7.0", "1", false), Some(scan), &errors);
        assert!(!t.contains("Smith") && !t.contains("Jane"), "{t}");
        assert!(t.contains(r"D:\<user> 1.00 GB") && t.contains(r"C:\Users\<user>\big.iso"), "{t}");
    }

    #[test]
    fn report_text_before_scan() {
        let t = report_text_of(&minsu(), ("0.7.0", "26300", true), None, &[]);
        assert!(t.contains("0.7.0") && t.contains("26300") && t.contains("[최근 오류]"), "{t}");
        for k in ["[요약]", "[주인별]", "[정리 제안]", "[분류 안 됨", "스캔 대상"] {
            assert!(!t.contains(k), "{k} before a scan:\n{t}");
        }
    }
}
