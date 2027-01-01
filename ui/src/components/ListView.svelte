<script lang="ts">
  import type { NodeView } from "../lib/api";
  import { formatBytes, percent } from "../lib/format";
  import HelpTip from "./HelpTip.svelte";

  let { items, parent, onopen }: { items: NodeView[]; parent: number; onopen: (id: number, name: string, allocated: number) => void } = $props();
  const pct = (n: NodeView) => (parent > 0 ? Math.min((n.allocated / parent) * 100, 100) : 0);
  const sized = (n: NodeView) => n.kind === "file" || n.kind === "dir";
  const kindText = (n: NodeView) =>
    n.kind === "denied" ? "확인 불가" : n.kind === "link" ? "링크" : n.virtual_row || n.system ? "시스템" : n.is_dir ? "폴더" : "파일";
</script>

<table>
  <thead><tr><th>이름</th><th>종류</th><th class="n">점유 크기</th><th class="n">논리 크기</th><th class="n" colspan="2">비율</th></tr></thead>
  <tbody>
    {#each items as n (n.id)}
      <tr class:foot={n.virtual_row}>
        <td class="nm">
          {#if n.virtual_row}
            $MFT (목록 밖)
          {:else if n.is_dir && n.has_children && n.kind !== "denied" && n.kind !== "link"}
            <button class="row" onclick={() => onopen(n.id, n.name, n.allocated)}>{n.name}</button>
          {:else}
            {n.name}
          {/if}
          {#if n.system && !n.virtual_row}<span class="mut">{n.system.label}</span> <HelpTip item={{ term: n.system.label, title: n.system.label, text: n.system.note }} />{/if}
        </td>
        <td class="mut">{kindText(n)}</td>
        <td class="n">{sized(n) ? formatBytes(n.allocated) : "—"}</td>
        <td class="n">{sized(n) ? formatBytes(n.logical) : "—"}</td>
        {#if sized(n) && !n.virtual_row}
          <td class="barcell"><span class="bar"><i style:width="{pct(n)}%"></i></span></td>
          <td class="n">{percent(n.allocated, parent)}</td>
        {:else}
          <td class="barcell"></td><td class="n">—</td>
        {/if}
      </tr>
    {:else}
      <tr><td class="mut" colspan="6">빈 폴더입니다</td></tr>
    {/each}
  </tbody>
</table>

<style>
  /* the table in its frame, with a quiet head row */
  table { width: 100%; border-collapse: separate; border-spacing: 0; background: var(--bg); border-radius: var(--radius-md); border: 1px solid var(--border); overflow: clip; }
  th, td { height: var(--row-h); padding: 0 var(--space-3); text-align: left; white-space: nowrap; border-bottom: 1px solid var(--border); }
  tbody tr:last-child td { border-bottom: 0; }
  /* sticky head: column names stay readable down a long folder (clip above keeps the table from becoming a scroll box) */
  th { position: sticky; top: 0; z-index: 1; height: 30px; background: var(--plate); color: var(--text-muted); font-size: var(--fs-caption); font-weight: var(--fw-medium); }
  th.n, td.n { text-align: right; }
  td.nm { width: 100%; max-width: 0; overflow: hidden; text-overflow: ellipsis; }
  td.nm .mut { margin-left: var(--space-2); }
  tbody tr:hover { background: var(--surface-hover); }
  .foot { color: var(--text-muted); }
  .row { height: auto; padding: 0; border: 0; border-radius: 0; background: none; box-shadow: none; color: inherit; font-weight: var(--fw-medium); text-align: left; }
  .row:not(:disabled):hover { background: none; text-decoration: underline; text-underline-offset: 2px; }
  .barcell { padding-right: 0; }
  /* percent column: fixed width and a 12px end gap so 7% and 47% line up off the window edge */
  tr > :last-child { min-width: 40px; padding-right: 20px; }
  tr > :first-child { padding-left: 20px; }
  .bar { display: block; width: 80px; height: 6px; overflow: hidden; background: var(--surface); border-radius: var(--radius-full); }
  tbody tr:hover .bar { background: var(--border); }
  @media (max-width: 620px) { th:nth-child(4), td:nth-child(4), .barcell { display: none; } } /* the logical size and the bar make room for the name */
  .bar i { display: block; height: 100%; background: var(--accent); border-radius: var(--radius-full); }
</style>
