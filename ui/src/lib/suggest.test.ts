import { describe, expect, it } from "vitest";
import type { BackupCand, SuggestionRow } from "./api";
import { formatBytes } from "./format";
import { bigBackup, candLabel, checkedTotal, confirmLabel, excludedText, shortPath, NO_BACKUP_CHECKED, canUninstall, otherRows, otherText, downloadText, NO_BACKUP, ownerKeyOf, restoreDoneText, unwritableText, restoreOverwriteText, strippedText, uninstallOutcomeText, grandTotal, groupSuggestions, leftDirsText, onedriveWarning, reasonText, recentMark, recentWarning, rowId, selectionSummary, skipReasonText, skipText } from "./suggest";

const MB = 1024 ** 2;
const GB = 1024 ** 3;
const r = (key: string, group: SuggestionRow["group"], bytes: number, over: Partial<SuggestionRow> = {}): SuggestionRow => ({
  key, name: key, bytes, counted: true, recent: false, node_id: 1, owner_id: null, last_used_unix: null, group, reasons: [], tool: null,
  project: false, idle_days: null, lose: null, how: null,
  days: null, source: null, start_menu_only: false, playtime_min: null, relaunch: null, never: false, share: null, deletable: true, blocked: null, ...over,
});

it("skipReasonText: Korean reason, detail once, no raw code", () => {
  const t = (reason: string, detail = "") => skipReasonText({ reason, detail });
  expect(["in_use", "denied", "link", "virtual_disk", "other"].map((r) => t(r))).toEqual(["사용 중", "권한 없음", "링크", "가상 디스크", "기타"]);
  expect(t("denied", "os error 5")).toBe("권한 없음 (os error 5)");
  expect(t("virtual_disk", "가상 디스크")).toBe("가상 디스크");
  expect(t("new_code")).toBe("기타");
});

describe("groupSuggestions", () => {
  it("groups in fixed order with totals excluding uncounted and dismissed", () => {
    const g = groupSuggestions([
      r("s1", "setting", 200 * MB), r("a", "removable", 300 * MB), r("b", "removable", 500 * MB),
      r("c", "rebuildable", GB, { counted: false }), r("d", "rebuildable", 2 * GB),
      r("e", "removable", GB),
    ], new Set(["e"]));
    expect(g.map((x) => x.group)).toEqual(["removable", "rebuildable", "setting"]);
    expect(g.map((x) => x.title)).toEqual(["바로 지워도 되는 것", "다시 만들 수 있는 것", "Windows 설정으로 줄이기"]);
    expect(g[0].total).toBe(800 * MB);
    expect(g[0].items.map((x) => x.key)).toEqual(["b", "a"]);
    expect(g[1].total).toBe(2 * GB);
    expect(g[1].items).toHaveLength(2);
    expect(grandTotal(g)).toBe(800 * MB + 2 * GB + 200 * MB);
  });
  it("items under 100 MB go to small and still count", () => {
    const g = groupSuggestions([r("a", "removable", 200 * MB), r("b", "removable", 50 * MB), r("c", "removable", 10 * MB)], new Set());
    expect(g[0].items.map((x) => x.key)).toEqual(["a"]);
    expect(g[0].small.count).toBe(2);
    expect(g[0].small.bytes).toBe(60 * MB);
    expect(g[0].small.items.map((x) => x.key)).toEqual(["b", "c"]);
    expect(g[0].total).toBe(260 * MB);
  });
  it("dismissed items move to hidden and leave total", () => {
    const g = groupSuggestions([r("a", "removable", 200 * MB), r("b", "removable", 50 * MB)], new Set(["a", "b"]));
    expect(g[0].hidden.map((x) => x.key)).toEqual(["a", "b"]);
    expect(g[0].items).toEqual([]);
    expect(g[0].small.count).toBe(0);
    expect(g[0].total).toBe(0);
  });
  it("small bytes sums all small items, total only counted", () => {
    const g = groupSuggestions([r("a", "rebuildable", 5 * MB, { counted: false }), r("b", "rebuildable", 7 * MB)], new Set());
    expect(g[1].small.bytes).toBe(12 * MB);
    expect(g[1].total).toBe(7 * MB);
  });
  it("same key with different node_id keeps both rows, unique ids, dismissed together", () => {
    const rows = [r("app:x:python", "removable", GB, { node_id: 1 }), r("app:x:python", "removable", GB, { node_id: 2 })];
    expect(groupSuggestions(rows, new Set())[0].items).toHaveLength(2);
    expect(new Set(rows.map(rowId)).size).toBe(2);
    expect(groupSuggestions(rows, new Set(["app:x:python"]))[0].hidden).toHaveLength(2);
  });
  it("grandTotal sums groups", () => {
    expect(grandTotal(groupSuggestions([r("a", "removable", GB), r("b", "setting", GB)], new Set()))).toBe(2 * GB);
    expect(grandTotal([])).toBe(0);
  });
});

describe("group head = every listed row", () => {
  const rows = () => [
    r("old", "rebuildable", 3 * GB), r("recent", "rebuildable", 2 * GB, { idle_days: 3, recent: true }),
    r("blk", "rebuildable", GB, { deletable: false, blocked: "x", counted: false, idle_days: 90 }),
    r("tiny", "rebuildable", 5 * MB, { idle_days: 1, recent: true }),
    r("hid", "rebuildable", 4 * GB), r("done", "rebuildable", 8 * GB),
    r("rp", "setting", 6 * GB, { counted: false, lose: "x", how: "y" }), r("hib", "setting", GB),
  ];
  it("head sums recent, blocked, unknown-amount and 기타 rows; dismissed and cleaned leave it", () => {
    const g = groupSuggestions(rows(), new Set(["hid"]), undefined, { done: 8 * GB });
    const reb = g.find((x) => x.group === "rebuildable")!;
    const listed = [...reb.items, ...reb.small.items].filter((x) => x.key !== "done");
    expect(reb.bytes).toBe(listed.reduce((s, x) => s + x.bytes, 0));
    expect(reb.bytes).toBe(6 * GB + 5 * MB);
    expect(g.find((x) => x.group === "setting")!.bytes).toBe(7 * GB);
  });
  it("되찾을 수 있음 counts recent caches, not blocked ones or unknown-amount settings", () => {
    const g = groupSuggestions(rows(), new Set(["hid"]), undefined, { done: 8 * GB });
    expect(g.find((x) => x.group === "rebuildable")!.total).toBe(5 * GB + 5 * MB);
    expect(grandTotal(g)).toBe(5 * GB + 5 * MB + GB);
  });
  it("cleaned and dismissed rows drop out of the head size", () => {
    const all = groupSuggestions(rows(), new Set()).find((x) => x.group === "rebuildable")!.bytes;
    const g = groupSuggestions(rows(), new Set(["hid"]), undefined, { done: 8 * GB }).find((x) => x.group === "rebuildable")!;
    expect(all - g.bytes).toBe(12 * GB);
  });
  it("recent mark only on deletable recent ② rows", () => {
    expect(recentMark(r("a", "rebuildable", 1, { idle_days: 3, recent: true }))).toBe("최근 사용 중 (3일 전)");
    expect(recentMark(r("a", "rebuildable", 1, { idle_days: 3, recent: true, project: true }))).toBe("최근 작업 중 (3일 전 수정)");
    expect(recentMark(r("a", "rebuildable", 1, { idle_days: 3, recent: true, deletable: false, blocked: "x" }))).toBe("");
    expect(recentMark(r("a", "rebuildable", 1, { idle_days: 40 }))).toBe("");
  });
});

describe("reasonText", () => {
  it("removable joins reasons", () => {
    const row = r("a", "removable", 3 * GB, { reasons: [["캐시", 2 * GB], ["로그", 300 * MB]] });
    expect(reasonText(row)).toBe(`캐시 ${formatBytes(2 * GB)} · 로그 ${formatBytes(300 * MB)}`);
  });
  it("rebuildable project boundary at 30 days", () => {
    expect(reasonText(r("a", "rebuildable", 1, { project: true, idle_days: 30, counted: true }))).toBe("30일간 수정 없는 프로젝트 · 다시 받거나 빌드하면 복구됩니다");
    expect(reasonText(r("a", "rebuildable", 1, { project: true, idle_days: 29, recent: true }))).toBe("최근 작업 중 (29일 전 수정) · 지우면 다시 받거나 빌드해야 해요");
  });
  it("rebuildable non-project boundary at 30 days", () => {
    expect(reasonText(r("a", "rebuildable", 1, { idle_days: 30, counted: true }))).toBe("마지막 사용 30일 전 · 다시 받거나 빌드하면 생깁니다");
    expect(reasonText(r("a", "rebuildable", 1, { idle_days: 29, recent: true }))).toBe("최근 사용 중 (29일 전) · 지우면 다음에 다시 생겨요");
  });
  it("blocked rebuildable is never called recent", () => {
    const blk = { deletable: false, blocked: "x", counted: false };
    expect(reasonText(r("a", "rebuildable", 1, { ...blk, idle_days: 90 }))).toBe("마지막 사용 90일 전 · 이 앱에서는 지울 수 없음");
    expect(reasonText(r("a", "rebuildable", 1, { ...blk, idle_days: 2, project: true, recent: true }))).toBe("마지막 사용 2일 전 · 이 앱에서는 지울 수 없음");
    expect(reasonText(r("a", "rebuildable", 1, blk))).toBe("수정 날짜 알 수 없음 · 이 앱에서는 지울 수 없음");
  });
  it("rebuildable with unknown idle", () => {
    expect(reasonText(r("a", "rebuildable", 1))).toBe("수정 날짜 알 수 없음 · 다시 받거나 빌드하면 생깁니다");
    expect(reasonText(r("a", "rebuildable", 1, { project: true }))).toBe("수정 날짜 알 수 없음 · 다시 받거나 빌드하면 복구됩니다");
  });
  it("setting, counted and not", () => {
    expect(reasonText(r("a", "setting", 1, { lose: "복원 지점", how: "시스템 보호에서 줄이기" }))).toBe("복원 지점 · 시스템 보호에서 줄이기");
    expect(reasonText(r("a", "setting", 1, { counted: false, lose: "x", how: "y" }))).toBe("줄일 수 있는 양을 알 수 없음 · x · y");
  });
});

describe("stale / unknown / notice", () => {
  const st = (k: string, b: number, o: Partial<SuggestionRow> = {}) => r(k, "stale", b, { counted: false, days: 120, source: "Steam", ...o });
  const un = (k: string, b: number) => r(k, "unknown", b, { counted: false });
  const nt = (k: string, b: number) => r(k, "notice", b, { counted: false, days: 25, source: "게임 바", share: 0.08 });
  it("groups appear in order: stale, notice, then unknown as its own group sorted big first", () => {
    const g = groupSuggestions([st("stale:a", GB), st("stale:b", 3 * GB), un("unknown:x", 2 * GB), un("unknown:y", 5 * GB), nt("notice:n", GB)], new Set());
    expect(g.map((x) => x.group)).toEqual(["removable", "rebuildable", "setting", "stale", "notice", "unknown"]);
    const s = g[3];
    expect(s.title).toBe("오래 안 쓴 게임·프로그램");
    expect(s.items.map((x) => x.key)).toEqual(["stale:b", "stale:a"]);
    expect(s.bytes).toBe(4 * GB);
    expect(g[4].items).toHaveLength(1);
    expect(g[5].title).toBe("사용 기록 확인 불가");
    expect(g[5].items.map((x) => x.key)).toEqual(["unknown:y", "unknown:x"]);
    expect(g[5].bytes).toBe(7 * GB);
  });
  it("stale, notice and unknown never in grandTotal", () => {
    const g = groupSuggestions([r("a", "removable", GB), st("stale:a", 3 * GB), un("unknown:x", 2 * GB), nt("notice:n", 4 * GB)], new Set());
    expect(grandTotal(g)).toBe(GB);
    expect(g.find((x) => x.group === "unknown")!.total).toBe(0);
  });
  it("dismissed stale and notice go to hidden, bytes drop", () => {
    const g = groupSuggestions([st("stale:a", GB), nt("notice:n", GB)], new Set(["stale:a", "notice:n"]));
    expect(g[3].hidden.map((x) => x.key)).toEqual(["stale:a"]);
    expect(g[3].items).toEqual([]);
    expect(g[3].bytes).toBe(0);
    expect(g[4].hidden).toHaveLength(1);
  });
  it("stale reasonText branches", () => {
    expect(reasonText(st("a", 1, { never: true }))).toBe("설치 후 실행 기록 없음 (Steam)");
    expect(reasonText(st("a", 1, { start_menu_only: true, days: 400, source: "시작 메뉴" }))).toBe("시작 메뉴에서 마지막으로 연 지 1년 1개월");
    expect(reasonText(st("a", 1))).toBe("마지막 실행 4개월 전 (Steam)");
    expect(reasonText(st("a", 1, { playtime_min: 1290, relaunch: "Steam" }))).toBe("마지막 실행 4개월 전 (Steam) · 누적 21시간 · Steam에서 다시 설치 가능");
    expect(reasonText(st("a", 1, { never: true, relaunch: "Steam" }))).toBe("설치 후 실행 기록 없음 (Steam) · Steam에서 다시 설치 가능");
  });
  it("notice reasonText", () => expect(reasonText(nt("n", 1))).toBe("디스크의 8% 차지 · 마지막 실행 25일 전 (게임 바)"));
  it("unknown-only: stale group is absent, unknown group has the rows and no reason text", () => {
    const g = groupSuggestions([r("u", "unknown", 2 * GB, { counted: false })], new Set());
    expect(g.find((x) => x.group === "stale")).toBeUndefined();
    const u = g.find((x) => x.group === "unknown")!;
    expect(u.items).toHaveLength(1);
    expect(reasonText(u.items[0])).toBe("");
  });
  it("no unknown rows: group not rendered", () => expect(groupSuggestions([st("stale:a", GB)], new Set()).some((x) => x.group === "unknown")).toBe(false));
});

describe("selectionSummary", () => {
  const rows = [
    r("a", "removable", 100), r("b", "rebuildable", 50), r("blk", "rebuildable", 70, { deletable: false, blocked: "x" }),
    r("dis", "removable", 30), r("done", "removable", 20), r("st", "stale", 900),
  ];
  it("counts only checked, deletable, undismissed, uncleaned ①② rows", () => {
    const all = new Set(["a", "b", "blk", "dis", "done", "st"]);
    expect(selectionSummary(rows, all, { done: 20 }, new Set(["dis"]))).toEqual({ count: 2, bytes: 150 });
  });
  it("is empty with nothing checked", () => {
    expect(selectionSummary(rows, new Set(), {}, new Set())).toEqual({ count: 0, bytes: 0 });
  });
});

describe("cleanup texts", () => {
  it("skipText: link and virtual disk fold into 기타, so the three parts sum to N", () => {
    expect(skipText({ in_use: 38, denied: 3, link: 0, virtual_disk: 0, other: 0 })).toBe("건너뜀 41개: 사용 중 38 · 권한 없음 3 · 기타 0");
    expect(skipText({ in_use: 1, denied: 0, link: 2, virtual_disk: 1, other: 4 })).toBe("건너뜀 8개: 사용 중 1 · 권한 없음 0 · 기타 7");
    expect(skipText({ in_use: 0, denied: 0, link: 3, virtual_disk: 0, other: 0 })).toBe("건너뜀 3개: 사용 중 0 · 권한 없음 0 · 기타 3");
  });
  it("leftDirsText: empty folders are reported apart from skipped files", () => {
    expect(leftDirsText(3)).toBe("남은 빈 폴더 3개 (OneDrive나 다른 프로그램이 막았을 수 있음)");
    expect(leftDirsText(0)).toBe("");
    expect(skipText({ in_use: 0, denied: 0, link: 0, virtual_disk: 0, other: 0 })).toBe("건너뜀 0개: 사용 중 0 · 권한 없음 0 · 기타 0");
  });
  it("warnings", () => {
    expect(recentWarning(5)).toBe("최근 사용 중 (5일 전) · 다시 빌드에 시간이 걸립니다");
    expect(onedriveWarning()).toBe("OneDrive와 동기화되는 폴더라 다른 기기에서도 지워집니다");
  });
});

describe("uninstall texts", () => {
  const res = (outcome: any, over = {}) => ({ outcome, freed_estimate: 2 * GB, leftover_bytes: 0, ...over });
  it("six outcomes", () => {
    expect(uninstallOutcomeText(res("gone"), "command")).toBe("제거됨 · 확보 약 2.00 GB");
    expect(uninstallOutcomeText(res("gone", { leftover_bytes: 5 * MB }), "command")).toBe("제거됨 · 확보 약 2.00 GB · 남은 데이터 5.00 MB가 있습니다 — 지우지 않았습니다");
    expect(uninstallOutcomeText(res("left"), "command")).toBe("설치 폴더가 아직 남아 있습니다 (취소했거나 제거가 계속 진행 중일 수 있습니다)");
    expect(uninstallOutcomeText(res("unknown"), "command")).toBe("제거 프로그램이 끝났습니다 · 다시 스캔해서 확인하세요");
    expect(uninstallOutcomeText(res("launched"), "steam")).toBe("Steam 창에서 제거를 마치면 [다시 스캔]");
    expect(uninstallOutcomeText(res("launched"), "windows_apps")).toBe("Windows 설정 창에서 제거를 마치면 [다시 스캔]");
    expect(uninstallOutcomeText(res("launched"), "command")).toBe("제거 프로그램 창에서 제거를 마치면 [다시 스캔]");
    expect(uninstallOutcomeText(res("uac_cancelled"), "command")).toBe("관리자 권한 요청이 취소되어 제거하지 않았습니다");
    expect(uninstallOutcomeText(res("backup_failed"), "command")).toBe("백업에 실패해 제거하지 않았습니다");
    expect(uninstallOutcomeText(res("launch_failed", { launch_error: "지정된 파일을 찾을 수 없습니다" }), "command")).toBe("제거 프로그램을 실행하지 못했습니다 (지정된 파일을 찾을 수 없습니다)");
  });
  it("download line only when known", () => {
    expect(downloadText(null)).not.toContain("다운로드");
    expect(downloadText(38 * GB)).toContain("다운로드 약 38.00 GB");
    expect(downloadText(null)).toContain("[설정 복원]");
    expect(downloadText(38 * GB, false)).toBe("되돌리기: 다시 설치 (다운로드 약 38.00 GB)");
    expect(downloadText(null, false)).not.toContain("설정 복원");
  });
  it("big backup is strictly over 1 GiB", () => {
    expect(bigBackup(GB)).toBe(false);
    expect(bigBackup(GB + 1)).toBe(true);
  });
  it("restore texts", () => {
    expect(restoreOverwriteText(0)).toBe("");
    expect(restoreOverwriteText(3)).toBe("기존 설정 3개 파일을 덮어씁니다");
    expect(restoreDoneText(7, 0)).toBe("복원 완료 7개 파일");
    expect(restoreDoneText(0, 18)).toBe("복원하지 못했습니다");
    expect(restoreDoneText(5, 2)).toBe("5개 복원, 2개 실패");
    expect(unwritableText("C:/PF/x")).toBe("이 위치는 쓸 수 없습니다 (관리자 권한 필요): C:/PF/x");
    expect(strippedText([])).toBe("");
    expect(strippedText(["/S"])).toBe("무인 옵션 /S을 빼고 실행했습니다");
    expect(NO_BACKUP).toBe("백업할 설정을 찾지 못했습니다 — 설정이 사라질 수 있습니다");
  });
  it("eligibility and owner key", () => {
    expect(canUninstall(r("stale:app:x:y", "stale", 1, { owner_id: 3 }))).toBe(true);
    expect(canUninstall(r("unknown:k", "unknown", 1, { owner_id: 3 }))).toBe(true);
    expect(canUninstall(r("notice:k", "notice", 1))).toBe(false);
    expect(canUninstall(r("k", "removable", 1, { owner_id: 3 }))).toBe(false);
    expect(ownerKeyOf(r("stale:app:x:y", "stale", 1))).toBe("app:x:y");
  });
  it("other list: own rows plus dismissed ④/⑤ owners, size desc", () => {
    const rows = [
      r("other:app:a", "other", 5, { owner_id: 1, name: "A" }),
      r("stale:app:b", "stale", 50, { owner_id: 2, days: 120, source: "게임 바" }),
      r("stale:app:c", "stale", 20, { owner_id: 3, days: 100, source: "게임 바" }),
      r("notice:app:d", "notice", 30, { owner_id: 4, days: 3, source: "Steam" }),
      r("stale:app:n", "stale", 40, { owner_id: 5, never: true }),
    ];
    const o = otherRows(rows, new Set(["stale:app:b", "notice:app:d", "stale:app:n"]));
    expect(o.map((x) => x.key)).toEqual(["other:app:b", "other:app:n", "other:app:d", "other:app:a"]);
    expect(o.every((x) => x.group === "other" && canUninstall(x))).toBe(true);
    expect(ownerKeyOf(o[0])).toBe("app:b");
    expect(otherRows(rows, new Set()).map((x) => x.key)).toEqual(["other:app:a"]);
  });
  it("other row text", () => {
    const t = new Date(2026, 11, 6, 23, 59).getTime() / 1000; // local time, so no timezone/midnight drift
    expect(otherText(r("other:k", "other", 1, { last_used_unix: t, days: 3, source: "Steam" }))).toBe("마지막 실행 2026-12-06 (Steam)");
    expect(otherText(r("other:k", "other", 1, { days: 3 }))).toBe("");
  });
});

describe("backup checkboxes", () => {
  const cand = (id: number, bytes: number, over: Partial<BackupCand> = {}): BackupCand => ({ id, sig: "s" + id, path: String.raw`C:\Users\me\AppData\Roaming\X` + id, kind: "dir", count: null, bytes, checked: true, reason: null, ...over });
  it("checkedTotal sums only checked ids", () => {
    const cs = [cand(0, 10), cand(1, 20), cand(2, 40)];
    expect(checkedTotal(cs, new Set([0, 2]))).toBe(50);
    expect(checkedTotal(cs, new Set())).toBe(0);
  });
  it("emphasis only above 1 GiB of the checked total", () => {
    const cs = [cand(0, GB), cand(1, 1)];
    expect(bigBackup(checkedTotal(cs, new Set([0])))).toBe(false);
    expect(bigBackup(checkedTotal(cs, new Set([0, 1])))).toBe(true);
  });
  it("excludedText shows name, size and reason; empty when nothing left out", () => {
    expect(excludedText([{ name: "cache", bytes: 2.73 * GB }])).toBe("빠진 것: cache 2.73 GB — 다시 만들어짐");
    expect(excludedText([{ name: "cache", bytes: MB }, { name: "logs", bytes: 2 * MB }])).toBe("빠진 것: cache 1.00 MB, logs 2.00 MB — 다시 만들어짐");
    expect(excludedText([])).toBe("");
  });
  it("labels: group as 작은 항목 N개, others relative to the profile", () => {
    const home = String.raw`C:\Users\me`;
    const g = cand(0, 1, { kind: "group", count: 7 });
    expect(candLabel(g)).toBe(`작은 항목 7개 · ${g.path}`);
    expect(candLabel({ ...g, path: String.raw`C:\Users\me\AppData\Roaming\A` }, home)).toBe(String.raw`작은 항목 7개 · ~\AppData\Roaming\A`);
    expect(candLabel(cand(0, 1), home)).toBe(String.raw`~\AppData\Roaming\X0`);
    expect(shortPath(String.raw`D:\Games\Save`, home)).toBe(String.raw`D:\Games\Save`);
    expect(shortPath(String.raw`C:\Users\other\AppData`, home)).toBe(String.raw`C:\Users\other\AppData`);
    expect(shortPath(String.raw`C:\Users\meow\x`, home)).toBe(String.raw`C:\Users\meow\x`);
    expect(shortPath(String.raw`C:\Users\me\x`, null)).toBe(String.raw`C:\Users\me\x`);
  });
  it("all unchecked switches the button and shows the warning text", () => {
    expect(confirmLabel(true, 2)).toBe("백업 후 제거");
    expect(confirmLabel(true, 0)).toBe("백업 없이 제거");
    expect(confirmLabel(false, 0)).toBe("제거");
    expect(NO_BACKUP_CHECKED).toBe("백업할 항목을 모두 해제했습니다 — 설정이 사라질 수 있습니다");
  });
});
