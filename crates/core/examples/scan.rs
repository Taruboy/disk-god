use disk_god_core::attribution::inventory::collect_inventory;
use disk_god_core::attribution::{attribute, Context, OwnerKind};
use disk_god_core::scan::{scan, Scan};
use disk_god_core::suggest::{suggest, SuggestKind};
use disk_god_core::usage::{eligible, OwnerUsage, RawRecord, UsageSource};
use disk_god_core::volume::volume_root;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

const GB: f64 = (1u64 << 30) as f64;
fn gb(b: u64) -> String {
    format!("{:.2} GB", b as f64 / GB)
}

fn main() {
    let root = PathBuf::from(std::env::args().nth(1).expect("usage: scan <path>"));
    let files = AtomicU64::new(0);
    let t = Instant::now();
    let s = scan(&root, &|n| files.store(n, Ordering::Relaxed)).expect("scan failed");
    let elapsed = t.elapsed().as_secs_f64();
    let (used, scanned) = (s.volume.used(), s.scanned_allocated());
    println!("volume used:  {}", gb(used));
    println!("scanned:      {} ({:.2}% of used)", gb(scanned), scanned as f64 * 100.0 / used.max(1) as f64);
    println!("unscannable:  {}", gb(s.unscannable()));
    println!("mft:          {}", gb(s.mft));
    let unexplained = s.unexplained();
    println!("unexplained:  {} ({:.2}% of used)", gb(unexplained), unexplained as f64 * 100.0 / used.max(1) as f64);
    println!("skipped:      {} paths", s.skipped.len());
    println!("elapsed:      {:.1} s", elapsed);
    println!("files:        {}", files.load(Ordering::Relaxed));
    println!("top 10:");
    for id in s.children_by_size(Scan::ROOT).into_iter().take(10) {
        println!("  {}  {}", s.path_of(id).display(), gb(s.nodes[id as usize].allocated));
    }
    let t = Instant::now();
    let vroot = volume_root(&root).expect("volume root");
    let inv = collect_inventory(&vroot);
    let a = attribute(&s, &inv, &Context::for_volume(&vroot));
    let attr_secs = t.elapsed().as_secs_f64();
    println!("attribution:  {:.1} s", attr_secs);
    unclassified_report(&s, &a, elapsed + attr_secs);
    const KINDS: [(OwnerKind, &str); 6] = [
        (OwnerKind::Game, "게임"),
        (OwnerKind::Program, "프로그램"),
        (OwnerKind::DevCache, "개발 캐시"),
        (OwnerKind::System, "시스템"),
        (OwnerKind::UserFiles, "사용자 파일"),
        (OwnerKind::Unlinked, "연결 안 됨"),
    ];
    let label = |k: OwnerKind| KINDS.iter().find(|(x, _)| *x == k).unwrap().1;
    let counts: Vec<String> =
        KINDS.iter().map(|(k, l)| format!("{} {}", l, a.owners.iter().filter(|o| o.kind == *k).count())).collect();
    let pct = |b: u64| b as f64 * 100.0 / used.max(1) as f64;
    println!("owners:       {} ({})", a.owners.len(), counts.join(" · "));
    println!("unclassified: {} ({:.2}% of used)", gb(a.unclassified), pct(a.unclassified));
    println!("unlinked:     {} ({:.2}% of used)", gb(a.unlinked), pct(a.unlinked));
    println!("top owners:");
    let mut top: Vec<_> = a.owners.iter().collect();
    top.sort_by_key(|o| std::cmp::Reverse(o.bytes));
    for o in top.into_iter().take(15) {
        let vd: u64 = o.locations.iter().map(|l| l.virtual_disk).sum();
        let vd = if vd > 0 { format!(" (가상 디스크 {})", gb(vd)) } else { String::new() };
        println!("  {} {}  {}{}", label(o.kind), o.name, gb(o.bytes), vd);
    }
    let t = Instant::now();
    let now = SystemTime::now();
    let raw = disk_god_core::usage::read_records(&mut Vec::new());
    let usage = disk_god_core::usage::attach(&s, &a, &raw, now);
    println!("usage step:   {:.3} s (read_records + attach)", t.elapsed().as_secs_f64());
    usage_report(&a, &raw, &usage);
    uninstall_report(&s, &a, now);
    let t = Instant::now();
    let sug = suggest(&s, &a, &usage, now);
    println!("suggest:      {:.2} s", t.elapsed().as_secs_f64());
    let group = |f: fn(&SuggestKind) -> bool| sug.iter().filter(move |x| f(&x.kind));
    let groups: [(&str, fn(&SuggestKind) -> bool); 6] = [
        ("① 지워도 되는 것", |k| matches!(k, SuggestKind::Removable { .. })),
        ("② 다시 만들 수 있는 것", |k| matches!(k, SuggestKind::Rebuildable { .. })),
        ("③ 설정으로 줄이기", |k| matches!(k, SuggestKind::Setting { .. })),
        ("④ 오래 안 쓴 것", |k| matches!(k, SuggestKind::Stale { .. })),
        ("확인 불가", |k| matches!(k, SuggestKind::Unknown)),
        ("⑤ 큰 용량 알림", |k| matches!(k, SuggestKind::Notice { .. })),
    ];
    for (l, f) in groups {
        let n = group(f).count();
        let total: u64 = group(f).map(|x| x.bytes).sum();
        let counted: u64 = group(f).filter(|x| x.counted).map(|x| x.bytes).sum();
        // 전체 = the UI's group head (no dismissed/cleaned here); counted = its part of 되찾을 수 있음
        println!("suggest {}: {}개, 전체 {}, counted {}", l, n, gb(total), gb(counted));
    }
    let headline: u64 = sug.iter().filter(|x| x.counted).map(|x| x.bytes).sum();
    println!("되찾을 수 있는 공간: {}", gb(headline));
    println!("counted total: {} bytes", headline);
    // 코어 값과 무관하게 개발 캐시 위치 아래 가상 디스크 파일을 직접 센다.
    let mut vd = 0u64;
    for l in a.owners.iter().filter(|o| o.kind == OwnerKind::DevCache).flat_map(|o| &o.locations) {
        vd += disk_god_core::attribution::rules::vdisk_under(&s, l.node);
    }
    println!("devcache vdisk: {} bytes", vd);
    db_marker_report(&s, &sug);
    let rebuild = |x: &&disk_god_core::suggest::Suggestion| matches!(x.kind, SuggestKind::Rebuildable { .. });
    let (rc, rt) = (sug.iter().filter(rebuild).filter(|x| x.counted).count(), sug.iter().filter(rebuild).count());
    let recent = sug.iter().filter(rebuild).filter(|x| x.recent).count();
    println!("② counted {} / 전체 {} (최근 사용 {})", rc, rt, recent);
    let mut r: Vec<_> = sug.iter().filter(rebuild).collect();
    r.sort_by_key(|x| std::cmp::Reverse(x.bytes));
    println!("② top 5:");
    for x in r.into_iter().take(5) {
        let idle = match &x.kind {
            SuggestKind::Rebuildable { idle_days: Some(d), .. } => format!("{}일", d),
            _ => "알 수 없음".to_string(),
        };
        println!("  {}  {}  idle {}", x.name, gb(x.bytes), idle);
    }
    // 정리 계획만 만든다. 지우지 않는다.
    let blocked = |x: &&disk_god_core::suggest::Suggestion| {
        matches!(x.kind, SuggestKind::Rebuildable { deletable: false, .. })
    };
    let cleanable: Vec<&disk_god_core::suggest::Suggestion> = sug
        .iter()
        .filter(|x| matches!(x.kind, SuggestKind::Removable { .. } | SuggestKind::Rebuildable { .. }))
        .collect();
    let del: Vec<_> = cleanable.iter().copied().filter(|x| !blocked(x)).collect();
    println!("cleanup deletable ①②: {}개, 예상 {}", del.len(), gb(del.iter().map(|x| x.bytes).sum()));
    println!("cleanup blocked ②: {}개", cleanable.iter().filter(|x| blocked(x)).count());
    let ctx = disk_god_core::cleanup::default_context(&s);
    let t = Instant::now();
    let plan = disk_god_core::cleanup::plan(&s, &a, &del, &ctx);
    println!("cleanup plan: {:.2} s", t.elapsed().as_secs_f64());
    println!(
        "plan items {}, roots {}, expected {}, rejected {}",
        plan.items().len(),
        plan.roots().len(),
        gb(plan.expected_bytes()),
        plan.rejected().len()
    );
    let mut by: std::collections::BTreeMap<&str, usize> = std::collections::BTreeMap::new();
    for r in plan.rejected() {
        *by.entry(r.reason).or_default() += 1;
    }
    for (reason, n) in by {
        println!("  rejected {}: {}", reason, n);
    }
    println!("inventory warnings: {}", inv.warnings.len());
}

/// '분류 안 됨' 항목 측정 (v0.6.4): 항목 수, 상위 20개 비율, 상위 10개, 계산 시간.
fn unclassified_report(s: &Scan, a: &disk_god_core::attribution::Attribution, scan_attr_secs: f64) {
    use disk_god_core::attribution::{top_items, unclassified_items};
    let t = Instant::now();
    let items = unclassified_items(s, &a.owners);
    let pass = t.elapsed().as_secs_f64();
    let (top, k, rest) = top_items(&items, 20);
    let top_bytes: u64 = top.iter().map(|i| i.bytes).sum();
    let total: u64 = items.iter().map(|i| i.bytes).sum();
    println!("unclassified items: {}", items.len());
    println!("unclassified top 20 coverage: {:.1}% (나머지 {}개 {})", top_bytes as f64 * 100.0 / a.unclassified.max(1) as f64, k, gb(rest));
    println!("unclassified sum check: items {} vs unclassified {} -> {}", total, a.unclassified, if total == a.unclassified { "equal" } else { "MISMATCH" });
    println!("unclassified pass: {:.3} s ({:.2}% of scan+attribution {:.1} s)", pass, pass * 100.0 / scan_attr_secs, scan_attr_secs);
    println!("unclassified top 10:");
    for i in top.iter().take(10) {
        let p = s.path_of(i.node).display().to_string();
        let label = if i.loose_files { format!("{p} 안의 파일 {}개", i.files) } else { p };
        println!("  {}  {}", label, gb(i.bytes));
    }
}

/// 로컬 날짜 YYYY-MM-DD. ponytail: UTC 오프셋은 환경변수 TZ_OFFSET_H(기본 9, 한국), 일광절약 미지원.
fn date(t: SystemTime) -> String {
    let off: i64 = std::env::var("TZ_OFFSET_H").ok().and_then(|v| v.parse().ok()).unwrap_or(9);
    let secs = t.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64) + off * 3600;
    let z = secs.div_euclid(86400) + 719468;
    let era = z.div_euclid(146097);
    let doe = z.rem_euclid(146097);
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    format!("{:04}-{:02}-{:02}", yoe + era * 400 + (m <= 2) as i64, m, d)
}

fn usage_report(
    a: &disk_god_core::attribution::Attribution,
    raw: &[RawRecord],
    usage: &std::collections::HashMap<disk_god_core::attribution::OwnerId, OwnerUsage>,
) {
    const SRC: [UsageSource; 3] = [UsageSource::Steam, UsageSource::GameBar, UsageSource::StartMenu];
    let steam_raw = a.owners.iter().filter(|o| o.last_played.is_some()).count();
    let count = |f: &dyn Fn(&disk_god_core::usage::RawRecord) -> bool| raw.iter().filter(|r| f(r)).count();
    println!("raw records: Steam(last_played) {}, 게임 바 {}, 시작 메뉴 exe {}, 시작 메뉴 lnk {}",
        steam_raw,
        count(&|r| r.source == UsageSource::GameBar),
        count(&|r| r.source == UsageSource::StartMenu && matches!(r.target, disk_god_core::usage::RawTarget::Exe(_))),
        count(&|r| r.source == UsageSource::StartMenu && matches!(r.target, disk_god_core::usage::RawTarget::Shortcut(_))));
    let att: Vec<String> = SRC
        .iter()
        .map(|s| format!("{} {}", s.label(), usage.values().flat_map(|u| &u.records).filter(|r| r.source == *s).count()))
        .collect();
    println!("attached records: {}", att.join(", "));
    let mut el: Vec<_> = a.owners.iter().filter(|o| eligible(o)).collect();
    let dated = |o: &disk_god_core::attribution::Owner| usage.get(&o.id).is_some_and(|u| u.last.is_some());
    println!("eligible owners with date: {} / {}", el.iter().copied().filter(|o| dated(o)).count(), el.len());
    el.sort_by_key(|o| std::cmp::Reverse(o.bytes));
    println!("top 10 eligible by size:");
    for o in el.iter().take(10) {
        let l = usage.get(&o.id).and_then(|u| u.last);
        let (d, src) = l.map_or(("-".to_string(), "-"), |(t, s)| (date(t), s.label()));
        println!("  {}  {}  last {}  {}  dated {}", o.name, gb(o.bytes), d, src, l.is_some());
    }
    println!("top 10 dated: {} / {}", el.iter().take(10).copied().filter(|o| dated(o)).count(), el.len().min(10));
}

/// 읽기만 한다: 제거 방법을 계산하고 백업 미리보기를 만든다. 아무것도 실행·복사·삭제하지 않는다.
fn uninstall_report(s: &Scan, a: &disk_god_core::attribution::Attribution, now: SystemTime) {
    use disk_god_core::uninstall::{method_for, UninstallMethod};
    let mut el: Vec<_> = a.owners.iter().filter(|o| eligible(o)).collect();
    el.sort_by_key(|o| std::cmp::Reverse(o.bytes));
    let (mut cmd, mut steam, mut apps) = (0, 0, 0);
    let mut none: std::collections::BTreeMap<&str, usize> = std::collections::BTreeMap::new();
    let mut stripped: Vec<(String, Vec<String>)> = Vec::new();
    let methods: Vec<_> = el.iter().map(|o| method_for(o)).collect();
    for (o, m) in el.iter().zip(&methods) {
        match m {
            Ok(UninstallMethod::Command(c)) => {
                cmd += 1;
                if !c.stripped.is_empty() {
                    stripped.push((o.name.clone(), c.stripped.clone()));
                }
            }
            Ok(UninstallMethod::SteamUri(_)) => steam += 1,
            Ok(UninstallMethod::WindowsApps) => apps += 1,
            Err(r) => *none.entry(r).or_default() += 1,
        }
    }
    let no: usize = none.values().sum();
    println!("uninstall: eligible {} -> 방법 있음 {} (command {}, steam {}, windows_apps {}), 없음 {}", el.len(), cmd + steam + apps, cmd, steam, apps, no);
    for (r, n) in &none {
        println!("  없음 사유 {}: {}", r, n);
    }
    println!("무인 옵션을 뺀 명령: {}개", stripped.len());
    for (n, t) in &stripped {
        println!("  {}  {}", n, t.join(" "));
    }
    // ponytail: preview는 읽기만 하며 dest는 계산만 한다. 임시 경로는 만들지 않는다.
    let root = std::env::temp_dir().join("disk-god-scan-dummy-backups");
    println!("top 10 eligible: 제거 방법 · 백업 예상");
    let targets = ["notion", "dawn", "hollow knight", "intellij"];
    let pick = |i: usize, o: &disk_god_core::attribution::Owner| i < 10 || targets.iter().any(|t| o.name.to_lowercase().contains(t));
    for (i, (o, m)) in el.iter().zip(&methods).enumerate().filter(|(i, (o, _))| pick(*i, o)) {
        let kind = match m {
            Ok(UninstallMethod::Command(c)) => format!("command ({})", c.exe.file_name().map_or(String::new(), |f| f.to_string_lossy().into_owned())),
            Ok(UninstallMethod::SteamUri(_)) => "steam".into(),
            Ok(UninstallMethod::WindowsApps) => "windows_apps".into(),
            Err(r) => format!("없음 ({r})"),
        };
        let p = disk_god_core::backup::preview(s, a, o, &root, now);
        let b: u64 = p.checked().map(|x| x.bytes).sum();
        let un: u64 = p.candidates.iter().filter(|c| !c.checked).map(|c| c.bytes).sum();
        let ex: u64 = p.excluded.iter().map(|x| x.1).sum();
        println!("  #{}{} {}  {}  {}  후보 {}  기본 체크 {} ({}곳)  체크 안 함 {}  빠진 것 {}", i + 1, if i < 10 { "" } else { "*" }, o.name, gb(o.bytes), kind, p.candidates.len(), gb(b), p.checked().count(), gb(un), gb(ex));
    }
}

/// 읽기만 한다: ①② 정리 대상 폴더 중 데이터베이스 표시 파일(holds_db_marker)이 든 폴더 상위 10개.
/// A2 전후 비교용. 폴더는 한 번만 센다(이미 센 폴더 안의 것은 건너뜀).
fn db_marker_report(s: &Scan, sug: &[disk_god_core::suggest::Suggestion]) {
    use disk_god_core::attribution::rules::is_db_marker;
    use disk_god_core::scan::NodeKind;
    let holds = |root: u32| {
        let mut st = vec![root];
        while let Some(id) = st.pop() {
            let n = &s.nodes[id as usize];
            if n.kind == NodeKind::File && is_db_marker(&n.name) {
                return true;
            }
            st.extend_from_slice(&n.children);
        }
        false
    };
    let mut seen = std::collections::HashSet::new();
    let mut v: Vec<(String, u64)> = Vec::new();
    for x in sug.iter().filter(|x| matches!(x.kind, SuggestKind::Removable { .. } | SuggestKind::Rebuildable { .. })) {
        for &r in &x.roots {
            let n = &s.nodes[r as usize];
            if n.is_dir && seen.insert(r) && holds(r) {
                v.push((s.path_of(r).display().to_string(), n.allocated));
            }
        }
    }
    v.sort_by_key(|x| std::cmp::Reverse(x.1));
    println!("db-marker blocked roots: {}개, {} bytes", v.len(), v.iter().map(|x| x.1).sum::<u64>());
    for (p, b) in v.iter().take(10) {
        println!("  {}  {}", p, gb(*b));
    }
}
