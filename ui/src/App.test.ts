// @vitest-environment jsdom
import { describe, expect, it, vi } from "vitest";
import { render, screen, fireEvent, waitFor } from "@testing-library/svelte";
import type { ScanSummary } from "./lib/api";
import * as api from "./lib/api";
import { formatBytes } from "./lib/format";
import App from "./App.svelte";

const summary: ScanSummary = {
  root_id: 1, root_path: "D:\\", total: 500, used: 300, scanned: 280, unscannable: 0, skipped_count: 0,
  finished_at: "2026-12-12T10:00:00Z", mft: 0, unexplained: 20, is_volume_root: true, elevated: false,
  unclassified: 0, unlinked: 0, inventory_warnings: 0,
};
vi.mock("./lib/api", async (orig) => ({
  ...(await orig<typeof import("./lib/api")>()),
  takeStartupScan: vi.fn(async () => null),
  onProgress: vi.fn(async () => () => {}),
  startScan: vi.fn(async () => summary),
  listChildren: vi.fn(async () => []),
  listOwners: vi.fn(async () => []),
  listSuggestions: vi.fn(async () => []),
  dismissedKeys: vi.fn(async () => []),
  listBackups: vi.fn(async () => []),
  listUnclassified: vi.fn(async () => ({ items: [], rest_count: 0, rest_bytes: 0 })),
}));

const hint = (d: string) => d + "\\ 전체를 읽어서 무엇이 공간을 쓰는지 보여줘요 (PC에 따라 수십 초에서 몇 분)";

describe("App header", () => {
  it("drive_switch_rescans", async () => {
    render(App);
    const input = screen.getByLabelText("드라이브") as HTMLInputElement;
    expect(screen.getByText(hint("C:"))).toBeTruthy();

    await fireEvent.input(input, { target: { value: "D:\\" } });
    expect(screen.getByText(hint("D:"))).toBeTruthy();
    await fireEvent.click(screen.getByRole("button", { name: "스캔 시작" }));
    await waitFor(() => expect(api.startScan).toHaveBeenLastCalledWith("D:\\"));

    // after a scan the same control rescans the newly chosen drive
    const again = await screen.findByRole("button", { name: "다시 스캔" });
    await fireEvent.input(input, { target: { value: "E:\\" } });
    await fireEvent.click(again);
    await waitFor(() => expect(api.startScan).toHaveBeenLastCalledWith("E:\\"));
    expect(screen.getByRole("button", { name: "도움말" })).toBeTruthy();
  });

  it("help_unavailable_before_scan_so_first_scan_tour_is_kept", async () => {
    render(App);
    expect(screen.queryByRole("button", { name: "도움말" })).toBeNull();
    await fireEvent.click(screen.getByRole("button", { name: "스캔 시작" }));
    expect(await screen.findByRole("dialog")).toBeTruthy();
  });

  it("start_title_only_before_scan", async () => {
    const title = () => screen.queryByRole("heading", { name: "스캔할 드라이브를 골라 주세요" });
    render(App);
    expect(title()).toBeTruthy();
    await fireEvent.click(screen.getByRole("button", { name: "설정 백업" })); // works before a scan, with its own heading
    expect(title()).toBeNull();
    expect(screen.getByRole("heading", { name: "설정 백업" })).toBeTruthy();
    await fireEvent.click(screen.getByRole("button", { name: "스캔 시작" }));
    await screen.findByRole("button", { name: "다시 스캔" });
    expect(title()).toBeNull();
  });

  it("page_head_names_the_tab", async () => {
    render(App);
    await fireEvent.click(screen.getByRole("button", { name: "스캔 시작" }));
    await screen.findByRole("button", { name: "다시 스캔" });
    for (const name of ["주인별", "폴더별", "정리 제안", "설정 백업"]) {
      await fireEvent.click(screen.getByRole("button", { name }));
      expect(screen.getByRole("heading", { level: 2, name })).toBeTruthy();
    }
  });

  it("status_bar_says_what_was_scanned_and_when", async () => {
    const { container } = render(App);
    const bar = () => container.querySelector(".status")!.textContent;
    expect(bar()).toContain("아직 스캔하지 않았어요");
    await fireEvent.click(screen.getByRole("button", { name: "스캔 시작" }));
    await screen.findByRole("button", { name: "다시 스캔" });
    expect(bar()).toContain("D:\\");
    expect(bar()).toContain(new Date(summary.finished_at).toLocaleString("ko-KR"));
  });

  // a program, not a page: no browser menu, and no reload that would throw the scan away
  it("no_browser_menu_reload_or_print", async () => {
    render(App);
    const menu = (el: Element) => fireEvent.contextMenu(el); // false = the default was prevented
    expect(await menu(screen.getByRole("button", { name: "설정 백업" }))).toBe(false);
    expect(await menu(screen.getByLabelText("드라이브"))).toBe(true); // copy and paste stay
    const text = screen.getByText(hint("C:"));
    getSelection()!.selectAllChildren(text);
    expect(await menu(text)).toBe(true); // selected text can be copied
    expect(await menu(screen.getByRole("button", { name: "설정 백업" }))).toBe(false); // but not from elsewhere
    getSelection()!.removeAllRanges();
    const key = (init: KeyboardEventInit) => fireEvent.keyDown(document.body, init);
    for (const k of [{ key: "F5" }, { key: "r", ctrlKey: true }, { key: "R", ctrlKey: true, shiftKey: true }, { key: "p", ctrlKey: true }]) expect(await key(k)).toBe(false);
    for (const k of [{ key: "r" }, { key: "c", ctrlKey: true }, { key: "Tab" }]) expect(await key(k)).toBe(true);
  });

  // only the list scrolls, so the keys that scroll must reach it after a click in the sidebar
  it("page_keys_scroll_the_list_from_the_sidebar", async () => {
    const { container } = render(App);
    const main = container.querySelector("main")!, by = vi.fn();
    main.scrollBy = by;
    await fireEvent.keyDown(screen.getByRole("button", { name: "설정 백업" }), { key: "PageDown" });
    expect(by).toHaveBeenCalledTimes(1);
    await fireEvent.keyDown(main, { key: "PageDown" }); // the browser does it there
    await fireEvent.keyDown(screen.getByLabelText("드라이브"), { key: "ArrowDown" }); // opens the drive list
    expect(by).toHaveBeenCalledTimes(1);
  });

  it("prescan_says_nothing_is_deleted_without_asking", async () => {
    const calm = "스캔은 파일을 읽기만 해요. 확인 없이 지우는 것은 없어요.";
    render(App);
    expect(screen.getByText(calm)).toBeTruthy();
    await fireEvent.click(screen.getByRole("button", { name: "스캔 시작" }));
    await screen.findByRole("button", { name: "다시 스캔" });
    expect(screen.queryByText(calm)).toBeNull();
  });

  it("report_button_visible_before_scan", async () => {
    render(App);
    expect(screen.getByRole("button", { name: "문제 알리기" })).toBeTruthy();
    await fireEvent.click(screen.getByRole("button", { name: "스캔 시작" }));
    await screen.findByRole("button", { name: "다시 스캔" });
    expect(screen.getByRole("button", { name: "문제 알리기" })).toBeTruthy();
  });

  it("first_scan_shows_centred_progress_until_done", async () => {
    let resolve!: (s: ScanSummary) => void;
    vi.mocked(api.startScan).mockImplementationOnce(() => new Promise((r) => (resolve = r)));
    let push!: (p: api.ScanProgress) => void;
    vi.mocked(api.onProgress).mockImplementationOnce(async (cb) => { push = cb; return () => {}; });
    render(App);
    await fireEvent.click(screen.getByRole("button", { name: "스캔 시작" }));
    await waitFor(() => expect(push).toBeTruthy());
    push({ files: 10, bytes: 290, used: 300, finishing: false });
    await waitFor(() => expect(screen.getByRole("progressbar").getAttribute("aria-valuenow")).toBe("90"));
    push({ files: 10, bytes: 290, used: 300, finishing: true });
    await waitFor(() => expect(screen.getByRole("progressbar").getAttribute("aria-valuenow")).toBe("99"));
    expect(screen.getByText(/결과 정리 중…/)).toBeTruthy();
    resolve(summary);
    await waitFor(() => expect(screen.queryByRole("progressbar")).toBeNull());
  });
});

describe("자세히 → 연결되지 않은 앱 데이터", () => {
  const owner = (id: number, kind: api.OwnerKind): api.OwnerRow => ({
    id, kind, name: `${kind}-${id}`, evidence: "", bytes: 1000 * id, removable: 0, user_data: 0, last_used: null, last_source: null, playtime_min: null, shared_name: false,
  });
  it("unlinked_link_switches_to_owners_and_opens_the_group", async () => {
    vi.mocked(api.startScan).mockResolvedValueOnce({ ...summary, unlinked: 2000 });
    vi.mocked(api.listOwners).mockResolvedValueOnce([owner(1, "game"), owner(2, "unlinked")]);
    const { container } = render(App);
    await fireEvent.click(screen.getByRole("button", { name: "스캔 시작" }));
    await fireEvent.click(await screen.findByRole("button", { name: "정리 제안" }));
    await fireEvent.click(screen.getByRole("button", { name: "자세히" }));
    await fireEvent.click(screen.getByRole("button", { name: "연결되지 않은 앱 데이터" }));
    const head = container.querySelector<HTMLButtonElement>('section[data-kind="unlinked"] .gh > button')!;
    await waitFor(() => expect(document.activeElement).toBe(head));
    expect(head.getAttribute("aria-expanded")).toBe("true");
    expect(screen.getByRole("button", { name: "주인별" }).getAttribute("aria-pressed")).toBe("true");
    expect(container.querySelector('section[data-kind="game"] .gh > button')!.getAttribute("aria-expanded")).toBe("false");
  });
  it("no_link_without_an_unlinked_group", async () => {
    vi.mocked(api.startScan).mockResolvedValueOnce({ ...summary, unlinked: 2000 });
    vi.mocked(api.listOwners).mockResolvedValueOnce([owner(1, "game")]);
    render(App);
    await fireEvent.click(screen.getByRole("button", { name: "스캔 시작" }));
    await fireEvent.click(await screen.findByRole("button", { name: "자세히" }));
    expect(screen.queryByRole("button", { name: "연결되지 않은 앱 데이터" })).toBeNull();
  });
});

describe("되찾을 수 있음 → 정리 제안", () => {
  const sug = (key: string, group: api.SuggestionRow["group"], bytes: number): api.SuggestionRow => ({
    key, name: key, bytes, counted: true, recent: false, node_id: 1, owner_id: null, last_used_unix: null, group, reasons: [], tool: null,
    project: false, idle_days: null, lose: null, how: null,
    days: null, source: null, start_menu_only: false, playtime_min: null, relaunch: null, never: false, share: null, deletable: true, blocked: null,
  });
  it("reclaim_link_switches_to_suggest_and_rings_the_counted_groups", async () => {
    vi.mocked(api.listSuggestions).mockResolvedValueOnce([sug("a", "removable", 500), sug("b", "rebuildable", 300), { ...sug("c", "stale", 900), counted: false }]);
    const { container } = render(App);
    await fireEvent.click(screen.getByRole("button", { name: "스캔 시작" }));
    const link = await screen.findByRole("button", { name: "되찾을 수 있음" });
    // its "?" is a separate control: opening it doesn't leave 주인별
    await fireEvent.click(screen.getByRole("button", { name: "되찾을 수 있는 공간 설명" }));
    expect(screen.getByRole("button", { name: "주인별" }).getAttribute("aria-pressed")).toBe("true");
    await fireEvent.click(link);
    const head = container.querySelector<HTMLButtonElement>('section[data-group="removable"] button.kind')!;
    await waitFor(() => expect(document.activeElement).toBe(head));
    expect(screen.getByRole("button", { name: "정리 제안" }).getAttribute("aria-pressed")).toBe("true");
    expect(container.querySelector('section[data-group="removable"]')!.classList.contains("flash")).toBe(true);
    expect(container.querySelector('section[data-group="rebuildable"]')!.classList.contains("flash")).toBe(true);
    expect(container.querySelector('section[data-group="stale"]')!.classList.contains("flash")).toBe(false); // not in the total
  });
  it("no_reclaim_link_when_nothing_to_reclaim", async () => {
    render(App);
    await fireEvent.click(screen.getByRole("button", { name: "스캔 시작" }));
    await screen.findByRole("button", { name: "다시 스캔" });
    expect(screen.queryByRole("button", { name: "되찾을 수 있음" })).toBeNull();
    expect(screen.getByText(/되찾을 수 있음/)).toBeTruthy();
  });
});

describe("분류 안 됨", () => {
  const GB = 1024 ** 3;
  const view: api.UnclassifiedView = {
    items: [
      { node_id: 7, path: "C:\\Data\\Old", loose_files: false, bytes: 3 * GB, files: 120, modified: 1_700_000_000 },
      { node_id: 8, path: "C:\\Data", loose_files: true, bytes: 1 * GB, files: 3, modified: null },
    ],
    rest_count: 4, rest_bytes: 0.1 * GB,
  };
  const scanWith = async (v: api.UnclassifiedView, unclassified = 4.1 * GB) => {
    vi.mocked(api.startScan).mockResolvedValueOnce({ ...summary, unclassified });
    vi.mocked(api.listUnclassified).mockResolvedValueOnce(v);
    const r = render(App);
    await fireEvent.click(screen.getByRole("button", { name: "스캔 시작" }));
    await screen.findByRole("button", { name: "다시 스캔" });
    return r;
  };
  const sec = (c: HTMLElement) => c.querySelector<HTMLElement>('section[data-kind="unclassified"]');

  it("unclassified_group_total_equals_summary", async () => {
    const { container } = await scanWith(view);
    await fireEvent.click(screen.getByRole("button", { name: "자세히" }));
    expect(container.querySelector(".facts")!.textContent).toContain(`분류 안 됨 ${formatBytes(4.1 * GB)}`);
    const head = sec(container)!.querySelector(".gh > button")!;
    expect(head.textContent).toContain(formatBytes(4.1 * GB));
    expect(head.textContent).toContain("6개");
  });
  it("unclassified_not_in_suggest", async () => {
    // a real suggestion, so the tab renders rows the assertion can search; every group opened so nothing hides
    vi.mocked(api.listSuggestions).mockResolvedValueOnce([{
      key: "removable:temp", name: "Windows 임시 파일", bytes: 500, counted: true, recent: false, node_id: 1, owner_id: null, last_used_unix: null, group: "removable",
      reasons: [], tool: null, project: false, idle_days: null, lose: null, how: null, days: null, source: null, start_menu_only: false,
      playtime_min: null, relaunch: null, never: false, share: null, deletable: true, blocked: null,
    }]);
    const { container } = await scanWith(view);
    await fireEvent.click(screen.getByRole("button", { name: "정리 제안" }));
    const suggest = container.querySelector('section[data-group="removable"]')!.closest<HTMLElement>("main > div")!; // SuggestView's wrapper
    for (let b; (b = suggest.querySelector<HTMLButtonElement>('button[aria-expanded="false"]:not(.q)')); ) await fireEvent.click(b);
    expect(suggest.textContent).toContain("Windows 임시 파일");
    expect(suggest.textContent).not.toContain("C:\\Data");
    expect(suggest.textContent).not.toContain("분류 안 됨");
  });
  it("unclassified_link_jumps_and_focuses", async () => {
    const { container } = await scanWith(view);
    await fireEvent.click(screen.getByRole("button", { name: "정리 제안" }));
    await fireEvent.click(screen.getByRole("button", { name: "자세히" }));
    await fireEvent.click(screen.getByRole("button", { name: "분류 안 됨" }));
    const head = sec(container)!.querySelector<HTMLButtonElement>(".gh > button")!;
    await waitFor(() => expect(document.activeElement).toBe(head));
    expect(head.getAttribute("aria-expanded")).toBe("true");
    expect(screen.getByRole("button", { name: "주인별" }).getAttribute("aria-pressed")).toBe("true");
  });
  it("no_unclassified_link_or_group_when_zero", async () => {
    const { container } = await scanWith({ items: [], rest_count: 0, rest_bytes: 0 }, 0);
    await fireEvent.click(screen.getByRole("button", { name: "자세히" }));
    expect(screen.queryByRole("button", { name: "분류 안 됨" })).toBeNull();
    expect(container.querySelector('[data-kind="unclassified"]')).toBeNull();
  });
  it("rescan_replaces_list", async () => {
    const { container } = await scanWith(view);
    expect(sec(container)).not.toBeNull();
    vi.mocked(api.listUnclassified).mockResolvedValueOnce({ items: [], rest_count: 0, rest_bytes: 0 });
    await fireEvent.click(screen.getByRole("button", { name: "다시 스캔" }));
    await waitFor(() => expect(sec(container)).toBeNull());
  });
  it("unclassified_load_failure_keeps_owners", async () => {
    vi.mocked(api.listOwners).mockResolvedValueOnce([{
      id: 1, kind: "game", name: "Foo", evidence: "", bytes: 1000, removable: 0, user_data: 0, last_used: null, last_source: null, playtime_min: null, shared_name: false,
    }]);
    vi.mocked(api.startScan).mockResolvedValueOnce({ ...summary, unclassified: 4.1 * GB });
    vi.mocked(api.listUnclassified).mockRejectedValueOnce("boom");
    const { container } = render(App);
    await fireEvent.click(screen.getByRole("button", { name: "스캔 시작" }));
    await screen.findByRole("button", { name: "다시 스캔" });
    expect(container.querySelector('[data-kind="game"]')).not.toBeNull();
    expect(sec(container)).toBeNull();
    expect(screen.getByRole("alert").textContent).toContain("분류 안 됨 목록을 불러오지 못했습니다");
    await fireEvent.click(screen.getByRole("button", { name: "자세히" }));
    expect(container.querySelector(".facts")!.textContent).toContain("분류 안 됨");
    expect(screen.queryByRole("button", { name: "분류 안 됨" })).toBeNull();
  });
});
