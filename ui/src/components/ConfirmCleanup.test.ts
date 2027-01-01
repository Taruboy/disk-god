// @vitest-environment jsdom
import { describe, expect, it } from "vitest";
import { render, screen } from "@testing-library/svelte";
import type { PlanItem, PlanView } from "../lib/api";
import { onedriveWarning, recentWarning } from "../lib/suggest";
import ConfirmCleanup from "./ConfirmCleanup.svelte";

const item = { key: "k", name: "node_modules", group: "rebuildable", expected_bytes: 1, files: 0, dirs: 0, recent_days: null, onedrive: false, rejected: 0 };
const plan = (o: Partial<PlanItem>): PlanView => ({ id: 1, items: [{ ...item, ...o }], expected_bytes: 1, rejected: [] });
const props = { busy: false, onconfirm: () => {}, oncancel: () => {} };

describe("ConfirmCleanup warnings", () => {
  it("onedrive_is_danger_and_recent_is_warn", () => {
    render(ConfirmCleanup, { ...props, plan: plan({ recent_days: 3, onedrive: true }) });
    expect(screen.getByText(onedriveWarning()).classList.contains("danger")).toBe(true);
    expect(screen.getByText(recentWarning(3)).classList.contains("warn")).toBe(true);
  });

  // a running program's unlocked files do get deleted, so the dialog must not promise to skip them
  it("only_promises_to_skip_locked_files", () => {
    render(ConfirmCleanup, { ...props, plan: plan({}) });
    const text = screen.getByRole("dialog").textContent;
    expect(text).toContain("사용 중이라 지울 수 없는 파일은 건너뜁니다.");
    expect(text).not.toContain("실행 중인 프로그램의 파일");
  });
});
