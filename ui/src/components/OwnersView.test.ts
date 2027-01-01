// @vitest-environment jsdom
import { describe, expect, it, vi } from "vitest";
import { render, fireEvent } from "@testing-library/svelte";
import type { UnclassifiedView } from "../lib/api";
import OwnersView from "./OwnersView.svelte";

const GB = 1024 ** 3;
const view: UnclassifiedView = {
  items: [
    { node_id: 7, path: "C:\\Data\\Old", loose_files: false, bytes: 3 * GB, files: 120, modified: 1_700_000_000 },
    { node_id: 8, path: "C:\\Data", loose_files: true, bytes: 1 * GB, files: 3, modified: null },
  ],
  rest_count: 4, rest_bytes: 0.1 * GB,
};
const setup = (unclassified: UnclassifiedView | null = view) => {
  const onpath = vi.fn();
  const r = render(OwnersView, { owners: [], unclassified, onpath, onerror: () => {} });
  const sec = () => r.container.querySelector<HTMLElement>('section[data-kind="unclassified"]');
  return { ...r, onpath, sec };
};

describe("분류 안 됨 group", () => {
  it("unclassified_group_has_no_actions", async () => {
    const { sec, onpath } = setup();
    const head = sec()!.querySelector<HTMLButtonElement>(".gh > button")!;
    expect(head.getAttribute("aria-expanded")).toBe("false"); // starts closed
    await fireEvent.click(head);
    const buttons = Array.from(sec()!.querySelectorAll("button"));
    for (const b of buttons) {
      expect(b === head || b.classList.contains("path") || b.getAttribute("aria-label") === "분류 안 됨 설명").toBe(true);
      expect(b.textContent).not.toMatch(/추천하지 않기|제거|정리|백업/);
    }
    expect(buttons.filter((b) => b.classList.contains("path"))).toHaveLength(2);
    const loose = buttons.find((b) => b.textContent === "C:\\Data 안의 파일 3개")!;
    await fireEvent.click(loose);
    expect(onpath).toHaveBeenCalledWith(8);
    expect(sec()!.textContent).toContain("나머지 작은 항목 4개");
  });

  it("unknown_mtime_shows_no_date", async () => {
    const { sec } = setup();
    await fireEvent.click(sec()!.querySelector(".gh > button")!);
    const rows = sec()!.querySelectorAll(".child");
    expect(rows[0].textContent).toMatch(/\d{4}-\d{2}-\d{2}/);
    expect(rows[1].textContent).not.toMatch(/\d{4}-\d{2}-\d{2}/);
    expect(rows[1].textContent).not.toContain("1601");
  });

  it("no_group_without_items", () => {
    expect(setup({ items: [], rest_count: 0, rest_bytes: 0 }).sec()).toBeNull();
    expect(setup(null).sec()).toBeNull();
  });
});
