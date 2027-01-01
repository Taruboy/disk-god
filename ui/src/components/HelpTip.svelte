<script module lang="ts">
  let seq = 0;
</script>

<script lang="ts">
  import { tick } from "svelte";
  import type { HelpItem } from "../lib/help";
  import { tips } from "../lib/helpOpen.svelte";
  import { placeBox } from "../lib/helpPos";

  let { item }: { item: HelpItem } = $props();
  const id = `help-${++seq}`;
  const open = $derived(tips.open === id);
  let root = $state<HTMLSpanElement>();
  let btn = $state<HTMLButtonElement>();
  let box = $state<HTMLDivElement>();
  let pos = $state<{ left: number; top: number; maxH?: number }>({ left: 0, top: 0 });

  function place() {
    if (!btn || !box) return;
    // scrollHeight + borders = full height even while an earlier max-height caps it
    const h = box.scrollHeight + box.offsetHeight - box.clientHeight;
    pos = placeBox(btn.getBoundingClientRect(), { w: box.offsetWidth, h }, { w: window.innerWidth, h: window.innerHeight });
  }
  async function toggle() {
    if (open) { tips.open = null; return; }
    tips.open = id;
    await tick();
    place();
  }
  function onkey(e: KeyboardEvent) {
    if (open && e.key === "Escape") { tips.open = null; btn?.focus(); }
  }
  function onclick(e: MouseEvent) {
    const t = e.target as Node;
    if (open && !root?.contains(t) && !box?.contains(t)) tips.open = null;
  }
  // the box is position: fixed, but inside a sticky group head (z-index: 1, its own stacking context) the next
  // group's head painted over it; living on <body> keeps it above every in-page layer
  function toBody(node: HTMLElement) {
    document.body.appendChild(node);
    return { destroy: () => node.remove() };
  }
</script>

<svelte:window onkeydown={onkey} {onclick} onresize={() => open && place()} onscrollcapture={() => open && place()} />

<span class="tip" bind:this={root}>
  <button bind:this={btn} class="q" aria-label="{item.term} 설명" aria-expanded={open} aria-controls={open ? id : undefined} onclick={toggle}>?</button>
  {#if open}
    <div bind:this={box} use:toBody {id} class="box" role="dialog" tabindex={pos.maxH ? 0 : undefined} aria-label="{item.term} 설명" style:left="{pos.left}px" style:top="{pos.top}px" style:max-height={pos.maxH ? `${pos.maxH}px` : null}>
      <b>{item.title}</b>
      <p>{item.text}</p>
    </div>
  {/if}
</span>

<style>
  .tip { display: inline-flex; flex: none; vertical-align: middle; }
  .q {
    width: 18px; height: 18px; margin: 1px; padding: 0; border-radius: 50%; flex: none;
    background: color-mix(in srgb, var(--text) 9%, transparent); color: var(--text); border: 0; box-shadow: none;
    font-size: 11px; font-weight: var(--fw-strong); line-height: 1;
  }
  .q:not(:disabled):hover, .q[aria-expanded="true"] { background: var(--accent); color: var(--on-accent); }
  .box {
    position: fixed; z-index: 5; box-sizing: border-box; width: min(320px, calc(100vw - 16px));
    padding: var(--space-3) var(--space-4); background: var(--bg); color: var(--text);
    border: 0; border-radius: var(--radius-inner); box-shadow: var(--float); line-height: 1.5;
    font-size: 13px; font-weight: var(--fw-regular); letter-spacing: -0.005em; text-align: left; white-space: normal; overflow-y: auto;
  }
  .box b { display: block; font-weight: var(--fw-strong); }
  .box p { margin: var(--space-1) 0 0; }
</style>
