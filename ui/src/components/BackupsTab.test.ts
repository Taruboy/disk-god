// @vitest-environment jsdom
import { beforeEach, describe, expect, it, vi } from "vitest";
import { render, screen, fireEvent, waitFor, cleanup } from "@testing-library/svelte";
import type { ScanSummary, BackupRow, UninstallResult as UR } from "../lib/api";
import * as api from "../lib/api";
import App from "../App.svelte";
import UninstallResult from "./UninstallResult.svelte";

const summary: ScanSummary = {
  root_id: 1, root_path: "D:\\", total: 500, used: 300, scanned: 280, unscannable: 0, skipped_count: 0,
  finished_at: "2026-12-12T10:00:00Z", mft: 0, unexplained: 20, is_volume_root: true, elevated: false,
  unclassified: 0, unlinked: 0, inventory_warnings: 0,
};
const rows: BackupRow[] = [
  { path: "p1", ok: true, name: "Cyberpunk 2077", created_at: "2026-11-02 21:14", bytes: 1000 },
  { path: "p2", ok: false, name: "Witcher 3", created_at: "2026-09-18 10:02", bytes: 0 },
];
vi.mock("../lib/api", async (orig) => ({
  ...(await orig<typeof import("../lib/api")>()),
  takeStartupScan: vi.fn(async () => null),
  onProgress: vi.fn(async () => () => {}),
  startScan: vi.fn(async () => summary),
  listChildren: vi.fn(async () => []),
  listOwners: vi.fn(async () => []),
  listUnclassified: vi.fn(async () => ({ items: [], rest_count: 0, rest_bytes: 0 })),
  listSuggestions: vi.fn(async () => []),
  dismissedKeys: vi.fn(async () => []),
  listBackups: vi.fn(async () => rows),
  tourDone: vi.fn(async () => true),
  setTourDone: vi.fn(async () => {}),
  restorePreview: vi.fn(async () => ({ name: "Cyberpunk 2077", created_at: "x", targets: [], unwritable: [], overwrite_files: 0, elevated: false, blocked: null })),
}));
const scan = async () => {
  await fireEvent.click(screen.getByRole("button", { name: "스캔 시작" }));
  await screen.findByRole("button", { name: "다시 스캔" });
};
beforeEach(() => { cleanup(); vi.mocked(api.listBackups).mockResolvedValue(rows); vi.mocked(api.listBackups).mockClear(); });

describe("설정 백업 tab", () => {
  it("tab_shows_list_newest_first_and_broken_row", async () => {
    render(App);
    await scan();
    await fireEvent.click(screen.getByRole("button", { name: "설정 백업" }));
    expect(await screen.findByText("Cyberpunk 2077")).toBeTruthy();
    expect(screen.getByText(/읽을 수 없는 백업/)).toBeTruthy();
    expect(screen.getAllByRole("button", { name: "복원" })).toHaveLength(1);
    expect(screen.getAllByRole("button", { name: "폴더 열기" })).toHaveLength(2);
  });

  it("empty_state", async () => {
    vi.mocked(api.listBackups).mockResolvedValue([]);
    render(App);
    await scan();
    await fireEvent.click(screen.getByRole("button", { name: "설정 백업" }));
    expect(await screen.findByText("아직 백업이 없어요. 정리 제안에서 게임·프로그램을 제거하면 설정을 먼저 백업해요.")).toBeTruthy();
  });

  it("before_scan_list_loads_but_restore_is_disabled_with_reason", async () => {
    render(App);
    await fireEvent.click(screen.getByRole("button", { name: "설정 백업" }));
    expect(await screen.findByText("Cyberpunk 2077")).toBeTruthy();
    expect((screen.getByRole("button", { name: "복원" }) as HTMLButtonElement).disabled).toBe(true);
    expect(screen.getAllByText("먼저 스캔해 주세요").length).toBeGreaterThan(0);
    await fireEvent.click(screen.getByRole("button", { name: "스캔 시작" }));
    await waitFor(() => expect((screen.getByRole("button", { name: "복원" }) as HTMLButtonElement).disabled).toBe(false));
  });

  it("suggest_tab_no_longer_has_the_backup_list", async () => {
    render(App);
    await scan();
    await fireEvent.click(screen.getByRole("button", { name: "정리 제안" }));
    expect(screen.queryByText(/설정 백업 \(/)).toBeNull();
    expect(api.listBackups).not.toHaveBeenCalled();
  });
});

describe("uninstall result link", () => {
  const res = (backup_path: string | null): UR => ({ outcome: "launched", launch_error: null, freed_estimate: 0, leftover_bytes: 0, backup_path, backup_failed: [], stripped: [] });
  const props = (r: UR, onbackups = vi.fn()) => ({ name: "X", method: "steam", result: r, scanBusy: false, onrecheck() {}, onrescan() {}, ondismiss() {}, onbackups });
  it("link_switches_tab_when_backup_made", async () => {
    const onbackups = vi.fn();
    render(UninstallResult, props(res("C:\b"), onbackups));
    await fireEvent.click(screen.getByRole("button", { name: "설정 백업" }));
    expect(onbackups).toHaveBeenCalled();
  });
  it("no_link_without_backup", () => {
    render(UninstallResult, props(res(null)));
    expect(screen.queryByRole("button", { name: "설정 백업" })).toBeNull();
  });
});
