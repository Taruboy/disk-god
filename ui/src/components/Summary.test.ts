// @vitest-environment jsdom
import { describe, expect, it, vi, beforeEach } from "vitest";
import { render, screen, fireEvent, waitFor } from "@testing-library/svelte";
import type { ScanSummary, SuggestionRow } from "../lib/api";
import { formatBytes } from "../lib/format";
import { suggestState } from "../lib/suggestState.svelte";
import Summary from "./Summary.svelte";
import SuggestView from "./SuggestView.svelte";

vi.mock("../lib/api", async (orig) => ({
  ...(await orig<typeof import("../lib/api")>()),
  setDismissed: vi.fn(async () => {}),
  listBackups: vi.fn(async () => []),
}));

const MB = 1024 ** 2;
const GB = 1024 ** 3;
const row = (key: string, bytes: number): SuggestionRow => ({
  key, name: key, bytes, counted: true, recent: false, node_id: 1, owner_id: null, last_used_unix: null, group: "removable", reasons: [], tool: null,
  project: false, idle_days: null, lose: null, how: null,
  days: null, source: null, start_menu_only: false, playtime_min: null, relaunch: null, never: false, share: null, deletable: true, blocked: null,
});
const sum = (o: Partial<ScanSummary> = {}): ScanSummary => ({
  root_id: 1, root_path: "C:\\", total: 500 * GB, used: 300 * GB, scanned: 280 * GB, unscannable: 2 * GB, skipped_count: 7,
  finished_at: "2026-12-12T10:00:00Z", mft: 0, unexplained: 20 * GB, is_volume_root: true, elevated: false,
  unclassified: 11 * GB, unlinked: 3 * GB, inventory_warnings: 0, ...o,
});
const noop = () => {};

beforeEach(() => suggestState.load([row("a", 500 * MB), row("b", 300 * MB)], [], true));

describe("Summary", () => {
  it("summary_matches_suggest_total_after_dismiss", async () => {
    const view = render(SuggestView, { owners: [], onpath: noop, onerror: noop, onrescan: noop, onrunning: noop, onbackups: noop, scanBusy: false });
    const s = render(Summary, { summary: sum(), onrescan: noop, busy: false });
    expect(s.container.textContent).toContain(`되찾을 수 있음 ${formatBytes(800 * MB)}`);
    expect(s.container.textContent).toContain(`되찾을 수 있음 ${formatBytes(suggestState.total)}`);

    await fireEvent.click(Array.from(view.container.querySelectorAll("button.kind")).find((b) => b.textContent?.includes("바로 지워도 되는 것"))!); // groups start closed (v0.6.2)
    await fireEvent.click(screen.getByLabelText("a 추천하지 않기"));
    await waitFor(() => expect(suggestState.total).toBe(300 * MB));
    expect(s.container.textContent).toContain(`되찾을 수 있음 ${formatBytes(300 * MB)}`);
    expect(s.container.textContent).toContain(`되찾을 수 있음 ${formatBytes(suggestState.total)}`);
  });

  it("summary_total_drops_after_cleanup", async () => {
    const view = render(SuggestView, { owners: [], onpath: noop, onerror: noop, onrescan: noop, onrunning: noop, onbackups: noop, scanBusy: false });
    const s = render(Summary, { summary: sum(), onrescan: noop, busy: false });
    suggestState.cleaned = { a: 500 * MB };
    await waitFor(() => expect(suggestState.total).toBe(300 * MB));
    expect(s.container.textContent).toContain(`되찾을 수 있음 ${formatBytes(300 * MB)}`);
    expect(s.container.textContent).toContain(`되찾을 수 있음 ${formatBytes(suggestState.total)}`);
  });

  it("shows 계산 중 until the suggestions are loaded", () => {
    suggestState.reset();
    const s = render(Summary, { summary: sum(), onrescan: noop, busy: false });
    expect(s.container.textContent).toContain("되찾을 수 있음 계산 중…");
  });

  it("folder_scan_summary_has_no_unexplained", () => {
    const s = render(Summary, { summary: sum({ is_volume_root: false, root_path: "C:\\dev" }), onrescan: noop, busy: false });
    const t = s.container.textContent ?? "";
    expect(t).toContain(`스캔한 크기 ${formatBytes(280 * GB)}`);
    expect(t).toContain("되찾을 수 있음");
    expect(t).not.toContain("원인 불명");
    expect(t).not.toContain("사용 ");
  });

  // .cover stretches a button's click area to its nearest positioned parent: outside the card that parent is the whole window
  it("only_the_card_button_covers_more_than_itself", async () => {
    const s = render(Summary, { summary: sum({ unclassified: GB, unlinked: GB }), onrescan: noop, busy: false, onreclaim: noop, onunclassified: noop, onunlinked: noop });
    await fireEvent.click(screen.getByRole("button", { name: "자세히" }));
    expect(screen.getByRole("button", { name: "연결되지 않은 앱 데이터" })).toBeTruthy();
    const covers = Array.from(s.container.querySelectorAll(".cover"));
    expect(covers.map((e) => e.textContent)).toEqual(["되찾을 수 있음"]);
    expect(covers[0].closest(".stat")).toBeTruthy();
  });

  it("folder_scan_keeps_details", async () => {
    const s = render(Summary, { summary: sum({ is_volume_root: false, root_path: "C:\\dev" }), onrescan: noop, busy: false });
    await fireEvent.click(screen.getByRole("button", { name: "자세히" }));
    expect(s.container.textContent).toContain(`스캔 불가 ${formatBytes(2 * GB)}`);
  });

  it("unexplained_tip_uses_scan_facts", async () => {
    const first = render(Summary, { summary: sum({ skipped_count: 7 }), onrescan: noop, busy: false });
    await fireEvent.click(screen.getByRole("button", { name: "원인 불명 설명" }));
    let t = screen.getByRole("dialog").textContent ?? "";
    expect(t).toContain("보통 수 GB");
    expect(t).toContain("읽지 못한 폴더 7개");
    expect(t).toContain("관리자로 다시 스캔하면");
    await fireEvent.click(screen.getByRole("button", { name: "원인 불명 설명" }));
    first.unmount();
    render(Summary, { summary: sum({ elevated: true }), onrescan: noop, busy: false });
    await fireEvent.click(screen.getByRole("button", { name: "원인 불명 설명" }));
    t = screen.getByRole("dialog").textContent ?? "";
    expect(t).not.toContain("관리자로 다시 스캔");
  });

  it("details_toggle_shows_extra_metrics", async () => {
    const s = render(Summary, { summary: sum(), onrescan: noop, busy: false });
    expect(s.container.textContent).toContain(`원인 불명 ${formatBytes(20 * GB)}`);
    expect(s.container.textContent).not.toContain("분류 안 됨");
    expect(screen.queryByText("관리자로 다시 스캔")).toBeNull();

    await fireEvent.click(screen.getByRole("button", { name: "자세히" }));
    const t = s.container.textContent ?? "";
    expect(t).toContain(`분류 안 됨 ${formatBytes(11 * GB)}`);
    expect(t).toContain(`연결되지 않은 앱 데이터 ${formatBytes(3 * GB)}`);
    expect(t).toContain("건너뛴 경로 7개");
    expect(screen.getByText("관리자로 다시 스캔")).toBeTruthy();

    await fireEvent.click(screen.getByRole("button", { name: "자세히" }));
    expect(s.container.textContent).not.toContain("분류 안 됨");
  });
});

describe("사용 기록 확인 불가 group", () => {
  const unk = (key: string, name: string, bytes: number, owner_id: number | null): SuggestionRow => ({ ...row(key, bytes), name, group: "unknown", counted: false, owner_id });
  const props = { owners: [], onpath: noop, onerror: noop, onrescan: noop, onrunning: noop, onbackups: noop, scanBusy: false };
  it("renders as its own group (expanded, big first), with [제거…] and no 추천하지 않기, outside the total", async () => {
    suggestState.load([row("a", 500 * MB), { ...row("stale:g", 8 * GB), group: "stale", counted: false, owner_id: 2 }, unk("unknown:s", "Small", 2 * GB, 9), unk("unknown:big", "Riders", 28 * GB, 8), unk("unknown:noowner", "NoOwner", GB, null)], [], true);
    const v = render(SuggestView, props);
    await fireEvent.click(Array.from(v.container.querySelectorAll("button.kind")).find((b) => b.textContent?.includes("사용 기록 확인 불가"))!); // groups start closed (v0.6.2)
    const heads = Array.from(v.container.querySelectorAll("button.kind")).map((b) => b.textContent ?? "");
    const h = heads.find((t) => t.includes("사용 기록 확인 불가"))!;
    expect(h).toBeTruthy();
    expect(h).toContain(formatBytes(31 * GB));
    const names = Array.from(v.container.querySelectorAll(".item .name")).map((n) => n.textContent ?? "");
    expect(names.findIndex((n) => n.includes("Riders"))).toBeLessThan(names.findIndex((n) => n.includes("Small")));
    expect(screen.getByLabelText("Riders 제거")).toBeTruthy();
    expect(screen.queryByLabelText("Riders 추천하지 않기")).toBeNull();
    expect(screen.queryByLabelText("NoOwner 제거")).toBeNull();
    expect(v.container.textContent).not.toContain("사용 기록 확인 불가 (");
    expect(render(Summary, { summary: sum(), onrescan: noop, busy: false }).container.textContent).toContain(`되찾을 수 있음 ${formatBytes(500 * MB)}`);
    expect(suggestState.total).toBe(500 * MB);
  });
  it("empty: group not rendered", () => {
    suggestState.load([row("a", 500 * MB)], [], true);
    const v = render(SuggestView, props);
    expect(v.container.textContent).not.toContain("사용 기록 확인 불가");
  });
});
