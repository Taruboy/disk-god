//! 정리 제안: ① 지워도 되는 캐시·로그(게임·프로그램), ② 다시 만들 수 있는 개발 캐시(+안 쓴 지 며칠),
//! ③ Windows 설정으로 줄일 수 있는 시스템 파일. 문장·합계는 UI가 만든다.

use std::collections::{HashMap, HashSet};
use std::time::SystemTime;

use crate::attribution::rules::{dev_tool_deletable, settings, suggest_cfg};
use crate::attribution::inventory::{SRC_RIOT, SRC_STEAM, SRC_XBOX};
use crate::attribution::{Attribution, Owner, OwnerId, OwnerKind};
use crate::usage::{eligible, OwnerUsage, UsageSource};
use crate::scan::{filetime_to_system, NodeId, NodeKind, Scan};

#[derive(Clone, Debug, PartialEq)]
pub enum SuggestKind {
    Removable { reasons: Vec<(&'static str, u64)> },
    /// `deletable` false: listed with `blocked` (why) instead of a checkbox.
    Rebuildable { tool: &'static str, project: bool, idle_days: Option<u64>, deletable: bool, blocked: Option<&'static str> },
    Setting { label: &'static str, lose: &'static str, how: &'static str },
    /// ④ 오래 안 쓴 게임·프로그램. `days` None = Steam 기록상 한 번도 안 함.
    Stale {
        days: Option<u64>,
        source: Option<UsageSource>,
        start_menu_only: bool,
        playtime_min: Option<u64>,
        relaunch: Option<&'static str>,
        never: bool,
    },
    /// 사용 기록 확인 불가인 큰 게임·프로그램.
    Unknown,
    /// ⑤ 최근에 쓴 큰 게임·프로그램 (볼륨 사용량 대비 `share`, 0~1).
    Notice { share: f64, days: u64, source: UsageSource },
    /// 그 밖의 게임·프로그램: eligible but in none of ④ / 확인 불가 / ⑤. A choice list, not a recommendation.
    Other { days: Option<u64>, source: Option<UsageSource> },
}

#[derive(Clone, Debug)]
pub struct Suggestion {
    pub key: String,
    pub name: String,
    pub bytes: u64,
    /// Counts toward the "can free" total (되찾을 수 있음): ① always, ② when the app may delete it, ③ per the rules.
    pub counted: bool,
    /// ② last used within `idle_days` (rules); does not change `counted`. The UI marks it and cleanup warns about it only on
    /// deletable rows.
    pub recent: bool,
    pub node: NodeId,
    pub owner: Option<OwnerId>,
    pub kind: SuggestKind,
    /// What cleanup would delete: ① the owner's `removable_roots`, ② the dev-cache folders; else empty.
    pub roots: Vec<NodeId>,
    /// ④/⑤/그 밖의: the real last-used time, when known.
    pub last_used: Option<SystemTime>,
}

/// 이보다 작은 제안은 UI가 기본으로 접는다.
pub fn small_bytes() -> u64 {
    suggest_cfg().small_bytes
}

/// Latest `modified` (FILETIME) under `start`, files only or folders only; 0 = nothing known.
/// Iterative; subtrees whose root satisfies `skip` are not entered (never `start` itself).
fn latest(scan: &Scan, start: NodeId, files: bool, skip: &dyn Fn(NodeId) -> bool) -> u64 {
    let (mut best, mut stack) = (0u64, vec![start]);
    while let Some(id) = stack.pop() {
        let n = &scan.nodes[id as usize];
        if id != start && n.is_dir && skip(id) {
            continue;
        }
        if if files { n.kind == NodeKind::File } else { n.is_dir } {
            best = best.max(n.modified);
        }
        stack.extend_from_slice(&n.children);
    }
    best
}

/// Whole days between `ft` and `now`; future → 0; unknown (0 or unrepresentable) → None.
fn idle_days(ft: u64, now: SystemTime) -> Option<u64> {
    let t = filetime_to_system(ft)?;
    Some(now.duration_since(t).map_or(0, |d| d.as_secs() / 86_400))
}

pub fn suggest(scan: &Scan, attr: &Attribution, usage: &HashMap<OwnerId, OwnerUsage>, now: SystemTime) -> Vec<Suggestion> {
    let cfg = suggest_cfg();
    let mut out = Vec::new();
    // Every dev-cache folder of every owner: project idle must not read files inside any of them.
    let caches: HashSet<NodeId> = attr
        .owners
        .iter()
        .filter(|o| o.kind == OwnerKind::DevCache)
        .flat_map(|o| o.locations.iter().map(|l| l.node))
        .collect();
    let mut memo: HashMap<NodeId, u64> = HashMap::new();
    for o in &attr.owners {
        match o.kind {
            OwnerKind::Game | OwnerKind::Program if o.removable > 0 => {
                let mut merged: HashMap<&'static str, u64> = HashMap::new();
                for l in &o.locations {
                    for &(why, b) in &l.removable_reasons {
                        *merged.entry(why).or_default() += b;
                    }
                }
                let mut reasons: Vec<_> = merged.into_iter().collect();
                reasons.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(b.0)));
                let Some(first) = o.locations.first() else { continue };
                out.push(Suggestion {
                    key: o.key.clone(),
                    name: o.name.clone(),
                    bytes: o.removable,
                    counted: true,
                    recent: false,
                    node: first.node,
                    owner: Some(o.id),
                    kind: SuggestKind::Removable { reasons },
                    roots: o.locations.iter().flat_map(|l| l.removable_roots.iter().copied()).collect(),
                    last_used: None,
                });
            }
            OwnerKind::DevCache => {
                let tool = o.dev_tool.unwrap_or("개발 캐시");
                let blocked = dev_tool_deletable(tool).err();
                let mut push = |key: String, name: String, bytes: u64, node: NodeId, project: bool, ft: u64, roots: Vec<NodeId>| {
                    if bytes == 0 {
                        return; // only virtual disks inside: nothing deletable
                    }
                    let idle = idle_days(ft, now);
                    out.push(Suggestion {
                        key,
                        name,
                        bytes,
                        counted: blocked.is_none(),
                        recent: idle.is_some_and(|d| d < cfg.idle_days),
                        node,
                        owner: Some(o.id),
                        kind: SuggestKind::Rebuildable { tool, project, idle_days: idle, deletable: blocked.is_none(), blocked },
                        roots,
                        last_used: None,
                    });
                };
                if let Some(p) = o.dev_project {
                    let ft = *memo.entry(p).or_insert_with(|| {
                        let skip = |id: NodeId| {
                            caches.contains(&id) || cfg.skip_dirs.iter().any(|s| s.eq_ignore_ascii_case(&scan.nodes[id as usize].name))
                        };
                        latest(scan, p, true, &skip)
                    });
                    push(o.key.clone(), o.name.clone(), o.removable, p, true, ft, o.locations.iter().map(|l| l.node).collect());
                } else {
                    for l in &o.locations {
                        let path = scan.path_of(l.node);
                        let name = if o.locations.len() == 1 {
                            o.name.clone()
                        } else {
                            format!("{} — {}", o.name, path.display())
                        };
                        let key = format!("dev-loc:{}", path.to_string_lossy().to_lowercase());
                        push(key, name, l.removable, l.node, false, latest(scan, l.node, false, &|_| false), vec![l.node]);
                    }
                }
            }
            OwnerKind::System if scan.is_volume_root && o.bytes > 0 => {
                // The owner's name is the [[system]] label, which [[setting]] reuses.
                let (Some(s), Some(first)) = (settings().iter().find(|s| s.label == o.name), o.locations.first()) else {
                    continue;
                };
                out.push(Suggestion {
                    key: o.key.clone(),
                    name: o.name.clone(),
                    bytes: o.bytes,
                    counted: s.counted,
                    recent: false,
                    node: first.node,
                    owner: Some(o.id),
                    kind: SuggestKind::Setting { label: &s.label, lose: &s.lose, how: &s.how },
                    roots: Vec::new(),
                    last_used: None,
                });
            }
            _ => {}
        }
        if eligible(o) {
            usage_suggestions(scan, o, usage.get(&o.id), now, &mut out);
        }
    }
    out.sort_by_key(|s| match s.kind {
        SuggestKind::Other { .. } => std::cmp::Reverse(s.bytes),
        _ => std::cmp::Reverse(u64::MAX), // stable: everything else keeps its order, ahead of 그 밖의
    });
    out
}

/// ④ 오래 안 씀 · 확인 불가 · ⑤ 큰 용량 알림. 합계에는 넣지 않는다 (`counted = false`).
fn usage_suggestions(scan: &Scan, o: &Owner, u: Option<&OwnerUsage>, now: SystemTime, out: &mut Vec<Suggestion>) {
    let cfg = suggest_cfg();
    let Some(first) = o.locations.first() else { return };
    let days = u.and_then(|u| u.last).map(|(t, src)| (now.duration_since(t).map_or(0, |d| d.as_secs() / 86_400), src));
    let never = u.is_some_and(|u| u.steam_never);
    let mut placed = false;
    let mut push = |prefix: &str, kind| {
        placed = true;
        out.push(Suggestion {
            key: format!("{prefix}:{}", o.key),
            name: o.name.clone(),
            bytes: o.bytes,
            counted: false,
            recent: false,
            node: first.node,
            owner: Some(o.id),
            kind,
            roots: Vec::new(),
            last_used: u.and_then(|u| u.last).map(|l| l.0),
        })
    };
    match days {
        Some((d, src)) if d >= cfg.stale_days => push(
            "stale",
            SuggestKind::Stale {
                days: Some(d),
                source: Some(src),
                start_menu_only: src == UsageSource::StartMenu && o.kind == OwnerKind::Program,
                playtime_min: u.and_then(|u| u.playtime_min),
                relaunch: relaunch(o),
                never: false,
            },
        ),
        Some((d, src)) => {
            let used = scan.volume.used();
            if scan.is_volume_root && d < cfg.notice_recent_days && used > 0 {
                let share = o.bytes as f64 / used as f64;
                if share >= cfg.notice_share {
                    push("notice", SuggestKind::Notice { share, days: d, source: src });
                }
            }
        }
        None if never => push(
            "stale",
            SuggestKind::Stale {
                days: None,
                source: None,
                start_menu_only: false,
                playtime_min: u.and_then(|u| u.playtime_min),
                relaunch: relaunch(o),
                never: true,
            },
        ),
        None if o.bytes >= cfg.unknown_min_bytes => push("unknown", SuggestKind::Unknown),
        None => {}
    }
    if !placed {
        out.push(Suggestion {
            key: format!("other:{}", o.key),
            name: o.name.clone(),
            bytes: o.bytes,
            counted: false,
            recent: false,
            node: first.node,
            owner: Some(o.id),
            kind: SuggestKind::Other { days: days.map(|d| d.0), source: days.map(|d| d.1) },
            roots: Vec::new(),
            last_used: u.and_then(|u| u.last).map(|l| l.0),
        });
    }
}

fn relaunch(o: &Owner) -> Option<&'static str> {
    match o.app_source? {
        s if s == SRC_STEAM => Some("Steam"),
        s if s == SRC_RIOT => Some("Riot"),
        s if s == SRC_XBOX => Some("Xbox"),
        _ => None,
    }
}
