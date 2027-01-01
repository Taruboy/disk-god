// @vitest-environment jsdom
import { describe, expect, it, vi } from "vitest";
import { render, fireEvent, screen, waitFor, cleanup } from "@testing-library/svelte";
import type { SuggestionRow } from "../lib/api";
import * as api from "../lib/api";
import { suggestState } from "../lib/suggestState.svelte";
import SuggestView from "./SuggestView.svelte";

vi.mock("../lib/api", async (orig) => ({ ...(await orig<typeof import("../lib/api")>()), setDismissed: vi.fn() }));

const row: SuggestionRow = {
  key: "cache:x", name: "X 캐시", bytes: 200 * 1024 ** 2, counted: true, recent: false, node_id: 3, owner_id: null, last_used_unix: null,
  group: "removable", reasons: [["임시 파일", 200 * 1024 ** 2]], tool: null, project: false,
  idle_days: null, lose: null, how: null, days: null, source: null, start_menu_only: false, playtime_min: null,
  relaunch: null, never: false, share: null, deletable: true, blocked: null,
};
const dismissWith = async (result: () => Promise<string | null>) => {
  cleanup();
  suggestState.load([row], [], true);
  vi.mocked(api.setDismissed).mockImplementation(result);
  const onerror = vi.fn();
  const { container } = render(SuggestView, { owners: [], onpath: () => {}, onerror, onrescan: () => {}, onrunning: () => {}, onbackups: () => {}, scanBusy: false });
  await fireEvent.click(container.querySelector<HTMLButtonElement>('section[data-group="removable"] button.kind')!);
  await fireEvent.click(screen.getByRole("button", { name: "X 캐시 추천하지 않기" }));
  return onerror;
};

describe("추천하지 않기", () => {
  it("dismiss_reports_unsaved_notice_and_errors", async () => {
    const notice = "설정 파일을 읽지 못해 이번에는 저장하지 않아요";
    let onerror = await dismissWith(async () => notice);
    await waitFor(() => expect(onerror).toHaveBeenCalledWith(notice));
    expect(suggestState.dismissed.has(row.key)).toBe(true); // applied on screen

    onerror = await dismissWith(async () => null);
    await waitFor(() => expect(suggestState.dismissed.has(row.key)).toBe(true));
    expect(onerror).not.toHaveBeenCalled();

    onerror = await dismissWith(() => Promise.reject("저장 실패"));
    await waitFor(() => expect(onerror).toHaveBeenCalledWith("저장 실패"));
    expect(suggestState.dismissed.has(row.key)).toBe(false);
  });
});

describe("group heads", () => {
  it("head_shows_one_size_and_the_recent_mark_sits_on_the_row", async () => {
    cleanup();
    const GB = 1024 ** 3;
    const reb = (key: string, bytes: number, o: Partial<SuggestionRow> = {}): SuggestionRow => ({ ...row, key, name: key, bytes, group: "rebuildable", reasons: [], tool: "npm", ...o });
    suggestState.load([
      reb("old", 3 * GB, { idle_days: 90 }), reb("fresh", 2 * GB, { idle_days: 3, recent: true }),
      reb("rustup", GB, { idle_days: 1, recent: true, deletable: false, blocked: "지우면 Rust를 다시 설치해야 합니다", counted: false }),
      { ...row, key: "stale:g", name: "G", bytes: 4 * GB, group: "stale", counted: false, owner_id: 2, days: 400, source: "Steam" },
    ], [], true);
    const { container } = render(SuggestView, { owners: [], onpath: () => {}, onerror: () => {}, onrescan: () => {}, onrunning: () => {}, onbackups: () => {}, scanBusy: false });
    const head = (g: string) => container.querySelector<HTMLButtonElement>(`section[data-group="${g}"] button.kind`)!;
    // name, count and one size: recent and blocked rows included, no mark or note in the head
    expect(head("rebuildable").querySelector(".n")!.textContent).toBe("6.00 GB");
    expect(head("rebuildable").textContent).not.toMatch(/최근|합계/);
    expect(head("rebuildable").querySelector(".cnt")!.textContent).toBe("3개");
    expect(head("stale").querySelector(".n")!.textContent).toBe("4.00 GB");
    expect(suggestState.total).toBe(5 * GB); // recent counted, rustup not
    await fireEvent.click(head("rebuildable"));
    const warn = Array.from(container.querySelectorAll('section[data-group="rebuildable"] .why .warn'), (e) => e.textContent);
    expect(warn).toEqual(["최근 사용 중 (3일 전)"]);
    expect(container.querySelector('section[data-group="rebuildable"]')!.textContent).toContain("최근 사용 중 (3일 전) · 지우면 다음에 다시 생겨요");
    expect(container.textContent).toContain("마지막 사용 1일 전 · 이 앱에서는 지울 수 없음");
  });
});
