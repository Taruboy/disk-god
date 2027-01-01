<script lang="ts">
  import { tick } from "svelte";
  import { STEPS } from "../lib/tour";
  import { tips } from "../lib/helpOpen.svelte";
  import { placeBox } from "../lib/helpPos";

  let { folder, ondone }: { folder: boolean; ondone: () => void } = $props();
  let i = $state(0);
  let box = $state<HTMLDivElement>();
  let pos = $state({ left: 8, top: 8, maxH: undefined as number | undefined, arrow: null as null | { x: number; up: boolean } });
  const step = $derived(STEPS[i]);
  const last = $derived(i === STEPS.length - 1);
  const target = () => document.querySelector<HTMLElement>(`[data-tour="${step.target}"]`);

  function place() {
    const t = target(), b = box;
    if (!b) return;
    const vp = { w: window.innerWidth, h: window.innerHeight };
    if (!t) { pos = { left: Math.max(8, (vp.w - b.offsetWidth) / 2), top: 8, maxH: undefined, arrow: null }; return; }
    const q = t.getBoundingClientRect();
    // a sidebar item: the bubble goes beside it, not over the items below it
    const side = !!t.closest(".tabs");
    const r = side ? { left: q.right + 12, right: q.right, top: q.top, bottom: q.top - 4, width: 0 } : q;
    const p = placeBox(r, { w: b.offsetWidth, h: b.scrollHeight + b.offsetHeight - b.clientHeight }, vp);
    const up = p.top >= r.bottom;
    pos = { maxH: undefined, ...p, arrow: side ? null : { x: Math.max(12, Math.min(r.left + Math.min(r.width / 2, 24) - p.left, b.offsetWidth - 12)), up } };
  }
  // ring on the current target only (no backdrop). Marked on <html>, not on the element, so a target that
  // re-renders mid-step (rescan, tab remount) still gets it; cleared when the step changes or the tour ends.
  $effect(() => {
    const html = document.documentElement;
    html.dataset.tourOn = step.target;
    return () => delete html.dataset.tourOn;
  });
  $effect(() => { void i; tick().then(() => { target()?.scrollIntoView?.({ block: "nearest" }); place(); box?.focus({ preventScroll: true }); }); });

  const next = () => (last ? ondone() : (i += 1));
  // capture phase: runs before a dialog's or "?" box's own Esc handler has closed it, so their state is still visible here
  function onkey(e: KeyboardEvent) {
    if (e.key !== "Escape" || e.defaultPrevented) return;
    if (tips.open !== null || document.querySelector('[aria-modal="true"]')) return; // that Esc belongs to the dialog / tip
    ondone();
  }
  function onboxkey(e: KeyboardEvent) {
    if (e.key === "Enter" && !(e.target as HTMLElement).closest("button")) { e.preventDefault(); next(); }
  }
</script>

<svelte:window onkeydowncapture={onkey} onresize={place} onscrollcapture={place} />

<!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
<div bind:this={box} class="bubble" role="dialog" aria-modal="false" aria-labelledby="tour-title" tabindex="-1"
  style:left="{pos.left}px" style:top="{pos.top}px" style:max-height={pos.maxH ? `${pos.maxH}px` : null} onkeydown={onboxkey}>
  {#if pos.arrow}<span class="arrow" class:up={pos.arrow.up} style:left="{pos.arrow.x - 4}px"></span>{/if}
  <b id="tour-title">{step.title} <span class="n">({i + 1}/{STEPS.length})</span></b>
  <p>{folder ? step.folderText : step.text}</p>
  <div class="btns">
    <button class="primary" onclick={next}>{last ? "마치기" : "다음"}</button>
    <button class="link" onclick={ondone}>건너뛰기</button>
  </div>
</div>

<style>
  /* ring as box-shadow so a tab button's own :focus-visible outline still shows */
  :global(html[data-tour-on="summary"] [data-tour="summary"]), :global(html[data-tour-on="owners"] [data-tour="owners"]),
  :global(html[data-tour-on="folders"] [data-tour="folders"]), :global(html[data-tour-on="suggest"] [data-tour="suggest"]), :global(html[data-tour-on="backups"] [data-tour="backups"]) {
    box-shadow: 0 0 0 2px var(--canvas), 0 0 0 4px var(--accent) !important; 
  }
  .bubble {
    position: fixed; z-index: 6; box-sizing: border-box; width: min(300px, calc(100vw - 16px)); max-height: calc(100vh - 16px); overflow: auto;
    padding: var(--space-4); background: var(--bg); color: var(--text);
    border: 0; border-radius: var(--radius-lg); box-shadow: var(--float);
  }
  .bubble b { font-weight: var(--fw-strong); }
  .n { font-size: var(--fs-caption); font-weight: var(--fw-regular); color: var(--text-muted); }
  p { margin: var(--space-1) 0 var(--space-3); }
  .btns { display: flex; justify-content: flex-end; align-items: center; gap: var(--space-3); }
  .arrow { position: absolute; width: 8px; height: 8px; background: var(--bg); border: 1px solid rgb(0 0 0 / 0.08); transform: rotate(45deg); }
  .arrow.up { top: -5px; border-right: 0; border-bottom: 0; }
  .arrow:not(.up) { bottom: -5px; border-left: 0; border-top: 0; }
</style>
