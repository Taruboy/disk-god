import { describe, expect, it } from "vitest";
import type { OwnerRow } from "./api";
import { breakdown, groupByKind, lastUsedText, removableNote, splitLocations } from "./owners";

const o = (id: number, kind: OwnerRow["kind"], bytes: number): OwnerRow =>
  ({ id, kind, name: "n" + id, evidence: "", bytes, removable: 0, user_data: 0, last_used: null, last_source: null, playtime_min: null, shared_name: false });
const GB = 1024 ** 3;

describe("groupByKind", () => {
  it("orders kinds, sums totals, drops empty kinds, sorts bytes desc", () => {
    const g = groupByKind([o(1, "unlinked", 5), o(2, "game", 10), o(3, "devcache", 7), o(4, "game", 30), o(5, "system", 1)]);
    expect(g.map((x) => x.kind)).toEqual(["game", "system", "devcache", "unlinked"]);
    expect(g[0].total).toBe(40);
    expect(g[0].rows.map((r) => r.id)).toEqual([4, 2]);
  });
  it("empty input gives no groups", () => expect(groupByKind([])).toEqual([]));
});

describe("breakdown", () => {
  const loc = { bytes: 10 * GB, removable: 2 * GB, user_data: 1 * GB, virtual_disk: 0, removable_reasons: [["로그", 2 * GB]] as [string, number][] };
  it("owned wording", () =>
    expect(breakdown(loc, false)).toBe("본체 7.00 GB · 지워도 되는 것 2.00 GB (로그 2.00 GB) · 사용자 데이터 1.00 GB"));
  it("owned drops zero parts", () =>
    expect(breakdown({ bytes: 5, removable: 0, user_data: 0, virtual_disk: 0, removable_reasons: [] }, false)).toBe("본체 5 B"));
  it("owned body mentions virtual disk", () =>
    expect(breakdown({ bytes: 9 * GB, removable: 0, user_data: 0, virtual_disk: 8 * GB, removable_reasons: [] }, false))
      .toBe("본체 9.00 GB (가상 디스크 8.00 GB 포함)"));
  it("unlinked lists virtual disk first, rest as 기타", () =>
    expect(breakdown({ bytes: 9 * GB, removable: 0, user_data: 0, virtual_disk: 8 * GB, removable_reasons: [] }, true))
      .toBe("가상 디스크 8.00 GB · 기타 1.00 GB"));
  it("unlinked has no verdict words", () => {
    const t = breakdown({ ...loc, removable_reasons: [["캐시", 2 * GB]] }, true);
    expect(t).toBe("캐시 2.00 GB · 설정·세이브 1.00 GB · 기타 7.00 GB");
    for (const w of ["지워도", "본체", "잔여물"]) expect(t).not.toContain(w);
  });
});

describe("removableNote", () => {
  it("regenerated data and .old wording, deduped", () =>
    expect(removableNote([["캐시", 1], ["업데이트 후 남은 이전 파일", 1]])).toBe(
      "다시 실행하면 새로 만들어지는 데이터입니다 / 업데이트 후 남은 이전 파일입니다"));
  it("log and crash dump notes are not 'regenerated'", () => {
    expect(removableNote([["로그", 1]])).toBe("지난 실행 기록입니다. 문제를 조사할 때가 아니면 보통 필요 없습니다");
    expect(removableNote([["크래시 덤프", 1]])).toBe("프로그램이 비정상 종료될 때 남긴 기록입니다. 오류 신고에 쓰지 않으면 보통 필요 없습니다");
    expect(removableNote([["캐시", 1]])).toBe("다시 실행하면 새로 만들어지는 데이터입니다");
  });
  it("unknown reasons (dev-cache tools) give nothing", () => expect(removableNote([["npm 캐시", 1]])).toBe(""));
});

describe("splitLocations", () => {
  it("install first, other second, empty dropped", () => {
    const g = splitLocations([{ in_install_dir: false, n: 1 }, { in_install_dir: true, n: 2 }]);
    expect(g.map((x) => [x.title, x.rows.map((r) => r.n)])).toEqual([["설치 폴더", [2]], ["다른 곳", [1]]]);
    expect(splitLocations([{ in_install_dir: false }]).map((x) => x.title)).toEqual(["다른 곳"]);
  });
});

describe("lastUsedText", () => {
  const t = new Date(2026, 10, 12, 12).getTime() / 1000;
  it("with playtime", () => expect(lastUsedText({ last_used: t, last_source: "Steam", playtime_min: 1290 })).toBe("마지막 실행 2026-11-12 (Steam) · 누적 21시간"));
  it("without playtime", () => expect(lastUsedText({ last_used: t, last_source: "게임 바", playtime_min: null })).toBe("마지막 실행 2026-11-12 (게임 바)"));
  it("no record shows nothing", () => expect(lastUsedText({ last_used: null, last_source: null, playtime_min: null })).toBe(""));
});
