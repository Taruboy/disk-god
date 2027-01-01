<script lang="ts">
  import { tick } from "svelte";
  import { ownerDetail, type LocationRow, type OwnerKind, type OwnerRow, type UnclassifiedRow, type UnclassifiedView } from "../lib/api";
  import { formatBytes, localDate } from "../lib/format";
  import { groupByKind, lastUsedText, unclassifiedCount } from "../lib/owners";
  import OwnerDetail from "./OwnerDetail.svelte";
  import { HELP } from "../lib/help";
  import { reveal as revealAt } from "../lib/reveal";
  import HelpTip from "./HelpTip.svelte";

  // reveal: bumped by the summary's 자세히 link; opens that group, scrolls to it, focuses its head and flashes it
  // unclassified: 분류 안 됨 items from the same scan as owners; shown last, with no row actions (they are not Owners)
  let { owners, unclassified = null, onpath, onerror, reveal = null }: {
    owners: OwnerRow[];
    unclassified?: UnclassifiedView | null;
    onpath: (nodeId: number) => void;
    onerror: (e: unknown) => void;
    reveal?: { kind: Key; n: number } | null;
  } = $props();
  type Key = OwnerKind | "unclassified";
  // a loose-file row already names its count in the label; unknown mtime shows no date at all
  const meta = (i: UnclassifiedRow) => [
    i.loose_files ? "" : `파일 ${i.files.toLocaleString("ko-KR")}개`,
    i.modified == null ? "" : `최근 수정 ${localDate(i.modified)}`,
  ].filter(Boolean).join(" · ");

  const groups = $derived(groupByKind(owners));
  const un = $derived(unclassified && unclassifiedCount(unclassified) > 0 ? {
    ...unclassified,
    count: unclassifiedCount(unclassified),
    total: unclassified.items.reduce((s, i) => s + i.bytes, unclassified.rest_bytes),
  } : null);
  // every group starts closed so the first view is the list of categories. App keeps this component mounted across
  // tab switches (hidden) and remounts it per scan ({#key owners}), so choices last the session and reset on rescan.
  let open = $state<Partial<Record<Key, boolean>>>({});
  const isOpen = (k: Key) => !!open[k];
  let heads: Partial<Record<Key, HTMLButtonElement>> = {};

  $effect(() => {
    if (!reveal) return;
    const k = reveal.kind;
    open[k] = true;
    tick().then(() => { const h = heads[k]; if (h) revealAt(h, [h.closest("section")!]); });
  });
  let expanded = $state<Record<number, boolean>>({});
  let details = $state<Record<number, LocationRow[]>>({});

  function toggleKind(k: Key) { open[k] = !isOpen(k); }
  async function toggleOwner(id: number) {
    expanded[id] = !expanded[id];
    if (expanded[id] && !details[id]) {
      try { details[id] = await ownerDetail(id); } catch (e) { expanded[id] = false; onerror(e); }
    }
  }
</script>

{#each groups as g (g.kind)}
  <section data-kind={g.kind}>
    <div class="gh">
      <button class="tr grp" bind:this={heads[g.kind]} aria-expanded={isOpen(g.kind)} onclick={() => toggleKind(g.kind)}>
        <span class="name"><span class="caret" aria-hidden="true"></span>{g.label} <span class="mut cnt">{g.rows.length}개</span></span><span class="n">{formatBytes(g.total)}</span>
      </button>
      {#if g.kind === "devcache"}<HelpTip item={HELP.devcache} />
      {:else if g.kind === "unlinked"}<HelpTip item={HELP.unlinked} />
      {:else}<span class="slot"></span>{/if}
    </div>
    {#if isOpen(g.kind)}
      {#each g.rows as o (o.id)}
        <button class="tr child" aria-expanded={!!expanded[o.id]} onclick={() => toggleOwner(o.id)}>
          <span class="name"><span class="caret" aria-hidden="true"></span>{o.name}{#if lastUsedText(o)} <span class="mut used">{lastUsedText(o)}</span>{/if}</span>
          <span class="n">{formatBytes(o.bytes)}</span>
        </button>
        {#if expanded[o.id]}
          <OwnerDetail owner={o} locations={details[o.id]} {onpath} />
        {/if}
      {/each}
    {/if}
  </section>
{/each}
{#if un}
  <section data-kind="unclassified">
    <div class="gh">
      <button class="tr grp" bind:this={heads.unclassified} aria-expanded={isOpen("unclassified")} onclick={() => toggleKind("unclassified")}>
        <span class="name"><span class="caret" aria-hidden="true"></span>분류 안 됨 <span class="mut cnt">{un.count}개</span></span><span class="n">{formatBytes(un.total)}</span>
      </button>
      <HelpTip item={HELP.unclassified} />
    </div>
    {#if isOpen("unclassified")}
      {#each un.items as i (i.node_id)}
        <div class="tr child">
          <span class="name">
            <button class="link path" title="폴더별 보기에서 열기" onclick={() => onpath(i.node_id)}>{i.loose_files ? `${i.path} 안의 파일 ${i.files.toLocaleString("ko-KR")}개` : i.path}</button>
            {#if meta(i)}<span class="mut used">{meta(i)}</span>{/if}
          </span>
          <span class="n">{formatBytes(i.bytes)}</span>
        </div>
      {/each}
      {#if un.rest_count > 0}
        <div class="tr child mut"><span class="name">나머지 작은 항목 {un.rest_count.toLocaleString("ko-KR")}개</span><span class="n">{formatBytes(un.rest_bytes)}</span></div>
      {/if}
    {/if}
  </section>
{/if}

<style>
  /* sizes share one right edge, 56 from the card: on heads card pad 16 + tip 20 + gap 8 + row pad 12, on rows margin 8 + pad 48 */
  .child { width: calc(100% - 2 * var(--space-2)); margin: 0 var(--space-2); padding-left: 42px; padding-right: 48px; }
  .gh + .child { margin-top: var(--space-2); }
  /* detail sizes too: the detail box already has 36 on the right (margin 16 + pad 20) */
  section :global(.locline) { padding-right: 20px; }
  .used { margin-left: var(--space-2); font-size: 13px; }
</style>
