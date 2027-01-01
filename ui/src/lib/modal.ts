import { tick } from "svelte";

/** Dialog behaviour shared by the uninstall/restore dialogs: focus `[data-initial]`, Esc cancels, Tab stays inside, focus returns to the opener. */
export function modal(node: HTMLElement, oncancel: () => void) {
  const opener = document.activeElement as HTMLElement | null;
  node.querySelector<HTMLElement>("[data-initial]")?.focus();
  const key = (e: KeyboardEvent) => {
    if (e.key === "Escape") { e.preventDefault(); oncancel(); return; }
    if (e.key !== "Tab") return;
    // inputs too: the uninstall dialog's backup checkboxes sit before the buttons and must stay reachable
    const f = Array.from(node.querySelectorAll<HTMLElement>("button:not([disabled]), input:not([disabled]), textarea:not([disabled])"));
    if (!f.length) { e.preventDefault(); return; }
    const first = f[0], last = f[f.length - 1], cur = document.activeElement;
    if (e.shiftKey && (cur === first || !node.contains(cur))) { e.preventDefault(); last.focus(); }
    else if (!e.shiftKey && (cur === last || !node.contains(cur))) { e.preventDefault(); first.focus(); }
  };
  window.addEventListener("keydown", key);
  return {
    update(f: () => void) { oncancel = f; },
    destroy() { window.removeEventListener("keydown", key); tick().then(() => opener?.isConnected && opener.focus()); },
  };
}
