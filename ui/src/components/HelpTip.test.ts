// @vitest-environment jsdom
import { describe, expect, it } from "vitest";
import { render, screen, fireEvent } from "@testing-library/svelte";
import { HELP, TAB_INTRO } from "../lib/help";
import { placeBox } from "../lib/helpPos";
import HelpTip from "./HelpTip.svelte";
import TabIntro from "./TabIntro.svelte";

const tip = (term: string) => screen.getByRole("button", { name: `${term} 설명` });

describe("HelpTip", () => {
  it("tip_opens_on_click_and_enter", async () => {
    render(HelpTip, { item: HELP.unexplained });
    const b = tip("원인 불명");
    expect(b.getAttribute("aria-expanded")).toBe("false");
    expect(screen.queryByRole("dialog")).toBeNull();
    await fireEvent.click(b);
    expect(b.getAttribute("aria-expanded")).toBe("true");
    expect(screen.getByRole("dialog").textContent).toContain(HELP.unexplained.title);
    expect(b.getAttribute("aria-controls")).toBe(screen.getByRole("dialog").id);
    await fireEvent.click(b); // toggles shut
    expect(screen.queryByRole("dialog")).toBeNull();
    // Enter on a native button fires click; the button must be a real <button>
    expect(b.tagName).toBe("BUTTON");
    await fireEvent.keyDown(b, { key: "Enter" });
    await fireEvent.click(b);
    expect(screen.getByRole("dialog")).toBeTruthy();
  });

  it("tip_closes_on_esc_and_outside", async () => {
    render(HelpTip, { item: HELP.unexplained });
    const b = tip("원인 불명");
    await fireEvent.click(b);
    await fireEvent.keyDown(window, { key: "Escape" });
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(document.activeElement).toBe(b);
    await fireEvent.click(b);
    expect(screen.getByRole("dialog")).toBeTruthy();
    await fireEvent.click(document.body);
    expect(screen.queryByRole("dialog")).toBeNull();
  });

  it("tip_box_lives_on_body_and_stays_open_on_inside_click", async () => {
    // inside a sticky group head (its own stacking context) the box was painted under the next group's head
    const { container } = render(HelpTip, { item: HELP.unexplained });
    await fireEvent.click(tip("원인 불명"));
    const box = screen.getByRole("dialog");
    expect(box.parentElement).toBe(document.body);
    expect(container.contains(box)).toBe(false);
    await fireEvent.click(box);
    expect(screen.getByRole("dialog")).toBeTruthy();
  });

  it("one_tip_at_a_time", async () => {
    render(HelpTip, { item: HELP.unexplained });
    render(HelpTip, { item: HELP.unclassified });
    await fireEvent.click(tip("원인 불명"));
    await fireEvent.click(tip("분류 안 됨"));
    expect(screen.getAllByRole("dialog")).toHaveLength(1);
    expect(tip("원인 불명").getAttribute("aria-expanded")).toBe("false");
    expect(tip("분류 안 됨").getAttribute("aria-expanded")).toBe("true");
  });

  it("every_term_has_copy", () => {
    const need = ["unexplained", "unclassified", "unlinked", "unscannable", "reclaimable", "removable", "rebuildable", "setting", "stale", "notice", "other", "backups", "devcache", "usageSources"];
    for (const k of need) expect(HELP, k).toHaveProperty(k);
    for (const [k, h] of Object.entries(HELP)) {
      expect(h.term.trim(), k).not.toBe("");
      expect(h.title.trim(), k).not.toBe("");
      expect(h.text.trim(), k).not.toBe("");
    }
  });

  it("tab_intro_per_tab", () => {
    for (const t of ["owners", "folders", "suggest", "backups"] as const) {
      const { container, unmount } = render(TabIntro, { tab: t });
      expect(TAB_INTRO[t].trim()).not.toBe("");
      expect(container.textContent).toContain(TAB_INTRO[t]);
      unmount();
    }
    expect(new Set(Object.values(TAB_INTRO)).size).toBe(4);
  });
});

describe("placeBox", () => {
  const vp = { w: 800, h: 600 };
  const box = { w: 320, h: 100 };
  const r = (left: number, top: number) => ({ left, right: left + 20, top, bottom: top + 20 });
  it("sits below the trigger", () => expect(placeBox(r(100, 100), box, vp)).toEqual({ left: 100, top: 124 }));
  it("clamps to the right edge", () => expect(placeBox(r(780, 100), box, vp).left).toBe(800 - 320 - 8));
  it("clamps to the left edge", () => expect(placeBox(r(-5, 100), box, vp).left).toBe(8));
  it("flips above when the bottom overflows", () => expect(placeBox(r(100, 560), box, vp).top).toBe(560 - 4 - 100));
  it("caps a box that fits neither side to the roomier side", () => {
    const tall = { w: 320, h: 900 };
    expect(placeBox(r(100, 100), tall, vp)).toEqual({ left: 100, top: 124, maxH: 600 - 8 - 124 });
    expect(placeBox(r(100, 500), tall, vp)).toEqual({ left: 100, top: 8, maxH: 500 - 4 - 8 });
  });
});
