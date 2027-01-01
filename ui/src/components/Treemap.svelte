<script lang="ts">
  import type { NodeView } from "../lib/api";
  import { formatBytes } from "../lib/format";
  import { layout } from "../lib/treemap";

  let { items, onopen }: { items: NodeView[]; onopen: (id: number, name: string, allocated: number) => void } = $props();
  let box: HTMLDivElement;
  let w = $state(0), h = $state(0);

  $effect(() => {
    const ro = new ResizeObserver(([e]) => { w = e.contentRect.width; h = e.contentRect.height; });
    ro.observe(box);
    return () => ro.disconnect();
  });

  const tiles = $derived(layout(items, w, h));
  const byId = $derived(new Map(items.map((n) => [n.id, n])));
  const cls = (t: { kind: string; system: boolean }) =>
    t.kind === "others" ? "others" : t.system ? "sys" : t.kind === "link" || t.kind === "denied" ? "dim" : t.kind;
  const pos = (t: { x0: number; y0: number; x1: number; y1: number }) =>
    `left:${t.x0}px;top:${t.y0}px;width:${t.x1 - t.x0}px;height:${t.y1 - t.y0}px`;
  const room = (t: { x0: number; y0: number; x1: number; y1: number }) => t.x1 - t.x0 > 60 && t.y1 - t.y0 > 32;
</script>

<div class="box" bind:this={box}>
  {#each tiles as t (t.id ?? "others")}
    {@const n = t.id === null ? undefined : byId.get(t.id)}
    {@const label = `${t.name}${n?.system ? ` (${n.system.label})` : ""}, ${formatBytes(t.bytes)}`}
    {#if n && n.is_dir && n.has_children && !n.virtual_row}
      <button class="tile {cls(t)}" style={pos(t)} title={label} aria-label={label} onclick={() => onopen(n.id, n.name, n.allocated)}>
        {#if room(t)}<span class="nm">{t.name}</span><span class="sz">{formatBytes(t.bytes)}</span>{/if}
      </button>
    {:else}
      <div class="tile {cls(t)}" style={pos(t)} title={label}>
        {#if room(t)}<span class="nm">{t.name}</span><span class="sz">{formatBytes(t.bytes)}</span>{/if}
      </div>
    {/if}
  {/each}
  {#if w > 0 && h > 0 && tiles.length === 0}
    <p class="empty">{items.length ? "표시할 항목이 없습니다 (크기가 0인 항목만 있음)" : "빈 폴더입니다"}</p>
  {/if}
</div>

<style>
  .box { position: relative; width: 100%; height: calc(100vh - 242px); min-height: 280px; overflow: hidden; }
  .tile {
    --c: var(--tm-dir); --fg: var(--text);
    position: absolute; box-sizing: border-box; overflow: hidden; margin: 0; padding: 6px var(--space-2);
    border: 1px solid var(--canvas); border-radius: 4px; background: var(--c); color: var(--fg); box-shadow: none;
    font: inherit; font-size: var(--fs-caption); line-height: 1.4; text-align: left; display: flex; flex-direction: column; gap: 0;
  }
  .empty { margin: var(--space-2); color: var(--text-muted); }
    button.tile:hover { background: var(--c); border-color: var(--border-strong); }
  button.tile:focus-visible { outline: var(--focus-ring); outline-offset: -3px; z-index: 1; }
  .nm { font-weight: var(--fw-strong); white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
  .sz { white-space: nowrap; font-variant-numeric: tabular-nums; }
  .dir { --c: var(--tm-dir); }
  .file { --c: var(--tm-file); }
  .sys { --c: var(--tm-sys); }
  .dim { --c: var(--tm-dim); --fg: var(--text-muted); }
  .others { --c: var(--tm-others); border-style: dashed; border-color: var(--border-strong); }
</style>
