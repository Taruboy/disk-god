// @vitest-environment jsdom
import { beforeEach, describe, expect, it, vi } from "vitest";
import { render, screen, fireEvent, waitFor, cleanup } from "@testing-library/svelte";
import type { ScanSummary } from "../lib/api";
import * as api from "../lib/api";
import { STEPS } from "../lib/tour";
import App from "../App.svelte";

const summary: ScanSummary = {
  root_id: 1, root_path: "D:\\", total: 500, used: 300, scanned: 280, unscannable: 0, skipped_count: 0,
  finished_at: "2026-12-12T10:00:00Z", mft: 0, unexplained: 20, is_volume_root: true, elevated: false,
  unclassified: 0, unlinked: 0, inventory_warnings: 0,
};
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
  listBackups: vi.fn(async () => []),
  tourDone: vi.fn(async () => false),
  setTourDone: vi.fn(async () => {}),
}));

const scan = async () => {
  await fireEvent.click(screen.getByRole("button", { name: "스캔 시작" }));
  await screen.findByRole("button", { name: "다시 스캔" });
};
const bubble = () => screen.queryByRole("dialog", { name: /\(\d\/5\)/ });

beforeEach(() => {
  cleanup();
  vi.mocked(api.tourDone).mockResolvedValue(false);
  vi.mocked(api.setTourDone).mockClear();
  vi.mocked(api.startScan).mockResolvedValue(summary);
});

describe("Tour", () => {
  it("tour_once", async () => {
    vi.mocked(api.tourDone).mockResolvedValue(true);
    render(App);
    await scan();
    await waitFor(() => expect(api.tourDone).toHaveBeenCalled());
    expect(bubble()).toBeNull();

    // not done: shows after the first scan only, even if the saved flag is still false
    cleanup();
    vi.mocked(api.tourDone).mockResolvedValue(false);
    render(App);
    await scan();
    expect(await screen.findByRole("dialog", { name: /1\/5/ })).toBeTruthy();
    await fireEvent.click(screen.getByRole("button", { name: "건너뛰기" }));
    expect(bubble()).toBeNull();
    await fireEvent.click(screen.getByRole("button", { name: "다시 스캔" }));
    await waitFor(() => expect(api.startScan).toHaveBeenCalledTimes(3));
    await new Promise((r) => setTimeout(r, 20));
    expect(bubble()).toBeNull();
  });

  it("walks_five_steps_and_marks_done", async () => {
    render(App);
    await scan();
    for (let i = 0; i < 4; i++) {
      expect((await screen.findByRole("dialog")).textContent).toContain(`(${i + 1}/5)`);
      await fireEvent.click(screen.getByRole("button", { name: "다음" }));
    }
    expect(screen.getByRole("dialog").textContent).toContain("(5/5)");
    expect(api.setTourDone).not.toHaveBeenCalled();
    await fireEvent.click(screen.getByRole("button", { name: "마치기" }));
    expect(bubble()).toBeNull();
    expect(api.setTourDone).toHaveBeenCalledWith(true);
  });

  it("skip_marks_done", async () => {
    render(App);
    await scan();
    await screen.findByRole("dialog");
    await fireEvent.click(screen.getByRole("button", { name: "건너뛰기" }));
    expect(bubble()).toBeNull();
    expect(api.setTourDone).toHaveBeenCalledWith(true);
  });

  it("esc_skips", async () => {
    render(App);
    await scan();
    await screen.findByRole("dialog");
    await fireEvent.keyDown(window, { key: "Escape" });
    expect(bubble()).toBeNull();
    expect(api.setTourDone).toHaveBeenCalledWith(true);
  });

  it("esc_in_dialog_does_not_skip_tour", async () => {
    render(App);
    await scan();
    await screen.findByRole("dialog", { name: /1\/5/ });
    const m = document.createElement("div");
    m.setAttribute("aria-modal", "true");
    document.body.append(m);
    await fireEvent.keyDown(window, { key: "Escape" });
    expect(bubble()).not.toBeNull();
    expect(api.setTourDone).not.toHaveBeenCalled();
    m.remove();
    // an open "?" box takes the Esc too
    await fireEvent.click(screen.getAllByRole("button", { name: /설명$/ })[0]);
    await fireEvent.keyDown(window, { key: "Escape" });
    expect(bubble()).not.toBeNull();
    expect(api.setTourDone).not.toHaveBeenCalled();
    await fireEvent.keyDown(window, { key: "Escape" }); // tip is shut now: this one skips
    expect(bubble()).toBeNull();
    expect(api.setTourDone).toHaveBeenCalledWith(true);
  });

  it("ring_is_not_an_inline_outline", async () => {
    render(App);
    await scan();
    await screen.findByRole("dialog");
    const el = document.querySelector<HTMLElement>('[data-tour="summary"]')!;
    expect(el.matches('html[data-tour-on="summary"] [data-tour="summary"]')).toBe(true);
    expect(el.style.outline).toBe("");
    // keyed on the step, not the element: a re-rendered target is still ringed
    const fresh = Object.assign(document.createElement("p"), { className: "line" });
    fresh.dataset.tour = "summary";
    document.body.append(fresh);
    expect(fresh.matches('html[data-tour-on="summary"] [data-tour="summary"]')).toBe(true);
    fresh.remove();
  });

  it("enter_goes_next_and_bubble_has_focus", async () => {
    render(App);
    await scan();
    const d = await screen.findByRole("dialog");
    await waitFor(() => expect(document.activeElement).toBe(d));
    expect(d.getAttribute("aria-modal")).toBe("false");
    await fireEvent.keyDown(d, { key: "Enter" });
    expect(screen.getByRole("dialog").textContent).toContain("(2/5)");
  });

  it("help_button_restarts", async () => {
    vi.mocked(api.tourDone).mockResolvedValue(true);
    render(App);
    await scan();
    expect(bubble()).toBeNull();
    await fireEvent.click(screen.getByRole("button", { name: "도움말" }));
    expect((await screen.findByRole("dialog")).textContent).toContain("(1/5)");
    await fireEvent.click(screen.getByRole("button", { name: "다음" }));
    expect(screen.getByRole("dialog").textContent).toContain("(2/5)");
    await fireEvent.click(screen.getByRole("button", { name: "도움말" }));
    expect(screen.getByRole("dialog").textContent).toContain("(1/5)");
  });

  it("folder_scan_step1_copy", async () => {
    vi.mocked(api.startScan).mockResolvedValue({ ...summary, is_volume_root: false, root_path: "D:/x" });
    render(App);
    await scan();
    const d = await screen.findByRole("dialog");
    expect(d.textContent).toContain(STEPS[0].folderText);
    expect(STEPS[0].folderText).not.toBe(STEPS[0].text);
    expect(d.textContent).not.toContain(STEPS[0].text);
  });

  it("failed_read_and_write_never_crash", async () => {
    vi.mocked(api.tourDone).mockRejectedValue("boom");
    vi.mocked(api.setTourDone).mockRejectedValue("boom");
    render(App);
    await scan();
    await fireEvent.click(await screen.findByRole("button", { name: "건너뛰기" }));
    expect(bubble()).toBeNull();
    expect(screen.queryByRole("alert")).toBeNull();
  });
});
