// @vitest-environment jsdom
import { describe, expect, it } from "vitest";
import { modal } from "./modal";

describe("modal", () => {
  it("tab_trap_reaches_checkboxes", () => {
    const node = document.createElement("div");
    node.innerHTML = `<input type="checkbox" id="c"><button data-initial id="cancel">취소</button><button id="go">제거</button>`;
    document.body.append(node);
    const m = modal(node, () => {});
    expect(document.activeElement?.id).toBe("cancel");
    document.getElementById("go")!.focus();
    window.dispatchEvent(new KeyboardEvent("keydown", { key: "Tab" }));
    expect(document.activeElement?.id).toBe("c"); // wraps to the first control, the checkbox
    window.dispatchEvent(new KeyboardEvent("keydown", { key: "Tab", shiftKey: true }));
    expect(document.activeElement?.id).toBe("go");
    m.destroy();
    node.remove();
  });
});
