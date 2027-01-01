import type { LocationRow, OwnerKind, OwnerRow, UnclassifiedView } from "./api";
import { formatBytes, localDate } from "./format";

const KINDS: { kind: OwnerKind; label: string }[] = [
  { kind: "game", label: "게임" },
  { kind: "system", label: "시스템" },
  { kind: "devcache", label: "개발 캐시" },
  { kind: "program", label: "프로그램" },
  { kind: "userfiles", label: "사용자 파일" },
  { kind: "unlinked", label: "연결되지 않은 앱 데이터" },
];

// 분류 안 됨 group size (items + remainder); the group and its 자세히 link exist only when this is > 0
export const unclassifiedCount = (v: UnclassifiedView | null) => (v ? v.items.length + v.rest_count : 0);

export interface KindGroup { kind: OwnerKind; label: string; total: number; rows: OwnerRow[] }

export function groupByKind(rows: OwnerRow[]): KindGroup[] {
  return KINDS.map((k) => {
    const r = rows.filter((o) => o.kind === k.kind).sort((a, b) => b.bytes - a.bytes);
    return { ...k, total: r.reduce((s, o) => s + o.bytes, 0), rows: r };
  }).filter((g) => g.rows.length > 0);
}

export const UNLINKED_NOTE =
  "설치된 프로그램 목록·게임 런처에서 이 폴더의 주인을 찾지 못했습니다. 이미 지운 프로그램의 데이터일 수 있습니다. 필요 여부는 직접 판단해 주세요.";

export const SHARED_NOTE =
  "여러 프로그램이 함께 쓰는 이름의 폴더라 주인을 가를 수 없습니다. 필요 여부는 직접 판단해 주세요.";

const REGEN = "다시 실행하면 새로 만들어지는 데이터입니다";
const REASON_NOTE: Record<string, string> = {
  "로그": "지난 실행 기록입니다. 문제를 조사할 때가 아니면 보통 필요 없습니다",
  "캐시": REGEN,
  "크래시 덤프": "프로그램이 비정상 종료될 때 남긴 기록입니다. 오류 신고에 쓰지 않으면 보통 필요 없습니다",
  "업데이트 후 남은 이전 파일": "업데이트 후 남은 이전 파일입니다",
};

// spec 4.3 explanation for an owned location's 지워도 되는 것; callers never use it on unlinked data.
export const removableNote = (reasons: [string, number][]) =>
  [...new Set(reasons.map(([r]) => REASON_NOTE[r]).filter(Boolean))].join(" / ");

// spec 5: 설치 폴더 / 다른 곳; empty groups dropped.
export function splitLocations<T extends { in_install_dir: boolean }>(locs: T[]): { title: string; rows: T[] }[] {
  return [
    { title: "설치 폴더", rows: locs.filter((l) => l.in_install_dir) },
    { title: "다른 곳", rows: locs.filter((l) => !l.in_install_dir) },
  ].filter((g) => g.rows.length > 0);
}

export const pct2 = (part: number, whole: number) => (whole > 0 ? ((part / whole) * 100).toFixed(2) : "0.00") + "%";

type Sizes = Pick<LocationRow, "bytes" | "removable" | "user_data" | "virtual_disk" | "removable_reasons">;

// Owned: 본체 · 지워도 되는 것 (reasons) · 사용자 데이터. Unlinked: type breakdown only, no verdict words.
export function breakdown(l: Sizes, unlinked: boolean): string {
  const reasons = l.removable_reasons.map(([r, b]) => `${r} ${formatBytes(b)}`);
  const parts: string[] = [];
  if (unlinked) {
    if (l.virtual_disk > 0) parts.push(`가상 디스크 ${formatBytes(l.virtual_disk)}`);
    parts.push(...reasons);
    if (l.user_data > 0) parts.push(`설정·세이브 ${formatBytes(l.user_data)}`);
    const rest = l.bytes - l.removable - l.user_data - l.virtual_disk;
    if (rest > 0) parts.push(`기타 ${formatBytes(rest)}`);
  } else {
    const body = l.bytes - l.removable - l.user_data;
    if (body > 0) parts.push(`본체 ${formatBytes(body)}${l.virtual_disk > 0 ? ` (가상 디스크 ${formatBytes(l.virtual_disk)} 포함)` : ""}`);
    if (l.removable > 0) parts.push(`지워도 되는 것 ${formatBytes(l.removable)}${reasons.length ? ` (${reasons.join(", ")})` : ""}`);
    if (l.user_data > 0) parts.push(`사용자 데이터 ${formatBytes(l.user_data)}`);
  }
  return parts.join(" · ");
}

// spec 5.2: nothing when there is no record; 누적 only when playtime is known.
export function lastUsedText(o: Pick<OwnerRow, "last_used" | "last_source" | "playtime_min">): string {
  if (o.last_used == null) return "";
  return `마지막 실행 ${localDate(o.last_used)} (${o.last_source})` + (o.playtime_min != null ? ` · 누적 ${Math.floor(o.playtime_min / 60)}시간` : "");
}
