import type { BackupCand, SkipCounts, SuggestGroupKey, SuggestionRow, UninstallResult } from "./api";
import { formatBytes, localDate, period } from "./format";

export interface SuggestGroup {
  // total: this group's part of 되찾을 수 있음 (counted rows only)
  group: SuggestGroupKey; title: string; total: number; items: SuggestionRow[];
  // bytes: the head size, every listed row (items + 기타) that is not dismissed or cleaned, counted or not
  bytes: number;
  small: { count: number; bytes: number; items: SuggestionRow[] }; hidden: SuggestionRow[];
}
const GROUPS: [SuggestGroupKey, string][] = [
  ["removable", "바로 지워도 되는 것"], ["rebuildable", "다시 만들 수 있는 것"], ["setting", "Windows 설정으로 줄이기"],
  ["stale", "오래 안 쓴 게임·프로그램"], ["notice", "크기 알림"], ["unknown", "사용 기록 확인 불가"],
];
export const rowId = (r: SuggestionRow) => `${r.key}|${r.node_id}`;

export function groupSuggestions(rows: SuggestionRow[], dismissed: Set<string>, smallBytes = 104_857_600, cleaned: Record<string, number> = {}): SuggestGroup[] {
  return GROUPS.flatMap(([group, title]) => {
    const mine = rows.filter((r) => r.group === group).sort((a, b) => b.bytes - a.bytes);
    const hidden = mine.filter((r) => dismissed.has(r.key));
    const shown = mine.filter((r) => !dismissed.has(r.key));
    const plain = group === "stale" || group === "notice" || group === "unknown"; // listed whole, no 기타 split
    const small = plain ? [] : shown.filter((r) => r.bytes < smallBytes);
    const sum = (xs: SuggestionRow[], all = false) => xs.reduce((s, r) => s + (all || r.counted ? r.bytes : 0), 0);
    const left = shown.filter((r) => !(r.key in cleaned)); // cleaned rows stay listed but leave both sizes
    // ④⑤ and 확인 불가 only exist when they have something to say
    if (plain && !mine.length) return [];
    return [{
      group, title, hidden, bytes: sum(left, true),
      items: plain ? shown : shown.filter((r) => r.bytes >= smallBytes),
      small: { count: small.length, bytes: sum(small, true), items: small },
      total: sum(left),
    }];
  });
}
export const grandTotal = (groups: SuggestGroup[]) => groups.reduce((s, g) => s + g.total, 0);

export function reasonText(r: SuggestionRow): string {
  if (r.group === "unknown") return "";
  if (r.group === "removable") return r.reasons.map(([why, b]) => `${why} ${formatBytes(b)}`).join(" · ");
  if (r.group === "rebuildable") {
    const n = r.idle_days;
    const when = n == null ? "수정 날짜 알 수 없음" : `마지막 사용 ${n}일 전`;
    if (!r.deletable) return `${when} · 이 앱에서는 지울 수 없음`; // blocked: never in 되찾을 수 있음, never called recent
    const mark = recentMark(r);
    if (r.project) return mark ? `${mark} · 지우면 다시 받거나 빌드해야 해요` : n == null ? `${when} · 다시 받거나 빌드하면 복구됩니다` : `${n}일간 수정 없는 프로젝트 · 다시 받거나 빌드하면 복구됩니다`;
    return mark ? `${mark} · 지우면 다음에 다시 생겨요` : `${when} · 다시 받거나 빌드하면 생깁니다`;
  }
  if (r.group === "stale") {
    const h = r.playtime_min != null ? ` · 누적 ${Math.floor(r.playtime_min / 60)}시간` : "";
    const re = r.relaunch ? ` · ${r.relaunch}에서 다시 설치 가능` : "";
    const head = r.never ? "설치 후 실행 기록 없음 (Steam)"
      : r.start_menu_only ? `시작 메뉴에서 마지막으로 연 지 ${period(r.days ?? 0)}`
      : `마지막 실행 ${period(r.days ?? 0)} 전 (${r.source})`;
    return head + h + re;
  }
  if (r.group === "notice") return `디스크의 ${Math.round((r.share ?? 0) * 100)}% 차지 · 마지막 실행 ${r.days}일 전 (${r.source})`;
  return (r.counted ? "" : "줄일 수 있는 양을 알 수 없음 · ") + `${r.lose} · ${r.how}`;
}
// ② deletable row used within the rules' idle_days (core sets `recent`); the row shows it up front, the head never does.
export const recentMark = (r: SuggestionRow) =>
  r.group !== "rebuildable" || !r.deletable || !r.recent || r.idle_days == null ? "" : r.project ? `최근 작업 중 (${r.idle_days}일 전 수정)` : `최근 사용 중 (${r.idle_days}일 전)`;

// Only ① and ② rows can be deleted, and only when the rules allow it and nothing hides or already cleaned them.
export const canCheck = (r: SuggestionRow, cleaned: Record<string, number>, dismissed: Set<string>) =>
  (r.group === "removable" || r.group === "rebuildable") && r.deletable && !dismissed.has(r.key) && !(r.key in cleaned);

export function selectionSummary(rows: SuggestionRow[], checked: Set<string>, cleaned: Record<string, number>, dismissed: Set<string>) {
  const picked = rows.filter((r) => checked.has(r.key) && canCheck(r, cleaned, dismissed));
  return { count: picked.length, bytes: picked.reduce((s, r) => s + r.bytes, 0) };
}

// link and virtual_disk fold into 기타, so the three parts always sum to N.
export const skipText = (c: SkipCounts) => {
  const other = c.link + c.virtual_disk + c.other;
  return `건너뜀 ${c.in_use + c.denied + other}개: 사용 중 ${c.in_use} · 권한 없음 ${c.denied} · 기타 ${other}`;
};
// Display only: core and actions.log keep the English codes. A detail that only repeats the label is dropped.
const SKIP_REASON: Record<string, string> = { in_use: "사용 중", denied: "권한 없음", link: "링크", virtual_disk: "가상 디스크", other: "기타" };
export const skipReasonText = (s: { reason: string; detail: string }): string => {
  const label = SKIP_REASON[s.reason] ?? "기타";
  return s.detail && s.detail !== label ? `${label} (${s.detail})` : label;
};
export const leftDirsText = (n: number) => (n > 0 ? `남은 빈 폴더 ${n}개 (OneDrive나 다른 프로그램이 막았을 수 있음)` : "");
export const recentWarning = (days: number) => `최근 사용 중 (${days}일 전) · 다시 빌드에 시간이 걸립니다`;
export const onedriveWarning = () => "OneDrive와 동기화되는 폴더라 다른 기기에서도 지워집니다";

// ---- uninstall (④ stale / 확인 불가 / ⑤ notice) ----
export const NO_METHOD = "제거 방법을 찾지 못했습니다 · Windows 설정 > 앱에서 지워 주세요";
export const NO_BACKUP = "백업할 설정을 찾지 못했습니다 — 설정이 사라질 수 있습니다";
export const BIG_BACKUP = 1024 ** 3;
// Row key is `{stale|unknown|notice|other}:{owner key}`; only these rows with an owner can be uninstalled.
export const canUninstall = (r: SuggestionRow) => (r.group === "stale" || r.group === "unknown" || r.group === "notice" || r.group === "other") && r.owner_id != null;
export const ownerKeyOf = (r: SuggestionRow) => r.key.slice(r.key.indexOf(":") + 1);
export const NO_BACKUP_CHECKED = "백업할 항목을 모두 해제했습니다 — 설정이 사라질 수 있습니다";
export const confirmLabel = (hasBackup: boolean, nChecked: number) => (!hasBackup ? "제거" : nChecked ? "백업 후 제거" : "백업 없이 제거");
export const checkedTotal = (cands: BackupCand[], checked: Set<number>) => cands.reduce((s, c) => s + (checked.has(c.id) ? c.bytes : 0), 0);
export const excludedText = (ex: { name: string; bytes: number }[]) =>
  ex.length ? `빠진 것: ${ex.map((e) => `${e.name} ${formatBytes(e.bytes)}`).join(", ")} — 다시 만들어짐` : "";
export const candLabel = (c: BackupCand, home?: string | null) => (c.kind === "group" ? `작은 항목 ${c.count ?? 0}개 · ${shortPath(c.path, home)}` : shortPath(c.path, home));
// Show a path under the user profile as ~\...
// Only the current user's profile (`home`) is shortened; another user's folder stays in full.
export const shortPath = (p: string, home?: string | null) => {
  if (!home) return p;
  const h = home.replace(/[\\/]+$/, "");
  const sep = p[h.length];
  return p.slice(0, h.length).toLowerCase() === h.toLowerCase() && (sep === "\\" || sep === "/") ? "~" + p.slice(h.length) : p;
};
export const bigBackup = (bytes: number) => bytes > BIG_BACKUP;
export const downloadText = (bytes: number | null, hasBackup = true) => {
  const dl = bytes == null ? "" : ` (다운로드 약 ${formatBytes(bytes)})`;
  return hasBackup ? `되돌리기: 다시 설치${dl} 후 [설정 복원]` : `되돌리기: 다시 설치${dl}`;
};

export function uninstallOutcomeText(r: Pick<UninstallResult, "outcome" | "freed_estimate" | "leftover_bytes"> & { launch_error?: string | null }, method: string): string {
  switch (r.outcome) {
    case "gone":
      return `제거됨 · 확보 약 ${formatBytes(r.freed_estimate)}` + (r.leftover_bytes > 0 ? ` · 남은 데이터 ${formatBytes(r.leftover_bytes)}가 있습니다 — 지우지 않았습니다` : "");
    case "left": return "설치 폴더가 아직 남아 있습니다 (취소했거나 제거가 계속 진행 중일 수 있습니다)";
    case "unknown": return "제거 프로그램이 끝났습니다 · 다시 스캔해서 확인하세요";
    case "launched": {
      const who = method === "steam" ? "Steam" : method === "windows_apps" ? "Windows 설정" : "제거 프로그램"; // command = stopped waiting
      return `${who} 창에서 제거를 마치면 [다시 스캔]`;
    }
    case "uac_cancelled": return "관리자 권한 요청이 취소되어 제거하지 않았습니다";
    case "backup_failed": return "백업에 실패해 제거하지 않았습니다";
    case "launch_failed": return `제거 프로그램을 실행하지 못했습니다 (${r.launch_error ?? ""})`;
  }
}
export const strippedText = (s: string[]) => (s.length ? `무인 옵션 ${s.join(" ")}을 빼고 실행했습니다` : "");

export const restoreOverwriteText = (n: number) => (n > 0 ? `기존 설정 ${n}개 파일을 덮어씁니다` : "");
export const restoreDoneText = (ok: number, failed: number) =>
  failed === 0 ? `복원 완료 ${ok}개 파일` : ok === 0 ? "복원하지 못했습니다" : `${ok}개 복원, ${failed}개 실패`;
export const unwritableText = (path: string) => `이 위치는 쓸 수 없습니다 (관리자 권한 필요): ${path}`;

// ---- 그 밖의 게임·프로그램: core's `other:` rows, plus owners the user hid from ④/⑤ with 추천하지 않기 ----
export function otherRows(rows: SuggestionRow[], dismissed: Set<string>): SuggestionRow[] {
  const hidden = rows
    .filter((r) => (r.group === "stale" || r.group === "notice") && dismissed.has(r.key))
    .map((r): SuggestionRow => ({ ...r, group: "other", key: `other:${ownerKeyOf(r)}` }));
  return [...rows.filter((r) => r.group === "other"), ...hidden].sort((a, b) => b.bytes - a.bytes);
}
export const otherText = (r: SuggestionRow) =>
  r.last_used_unix == null ? "" : `마지막 실행 ${localDate(r.last_used_unix)}${r.source ? ` (${r.source})` : ""}`;
