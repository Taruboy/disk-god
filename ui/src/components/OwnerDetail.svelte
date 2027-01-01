<script lang="ts">
  import { ownerUsage, type LocationRow, type OwnerRow, type UsageRow } from "../lib/api";
  import { formatBytes, localDate } from "../lib/format";
  import { HELP } from "../lib/help";
  import HelpTip from "./HelpTip.svelte";
  import { breakdown, removableNote, SHARED_NOTE, splitLocations, UNLINKED_NOTE } from "../lib/owners";

  let { owner, locations, onpath }: { owner: OwnerRow; locations: LocationRow[] | undefined; onpath: (nodeId: number) => void } = $props();
  const unlinked = $derived(owner.kind === "unlinked");
  // only programs and games have an install folder to split by
  const groups = $derived(
    !locations ? [] : owner.kind === "game" || owner.kind === "program" ? splitLocations(locations) : [{ title: "", rows: locations }],
  );
  let usage = $state<UsageRow[]>([]);
  $effect(() => {
    if (owner.kind !== "game" && owner.kind !== "program") return;
    let live = true;
    ownerUsage(owner.id).then((u) => live && (usage = u)).catch(() => {}); // the 사용 기록 list is optional detail
    return () => (live = false);
  });
</script>

<div class="detail">
  <div class="mut">근거: {owner.evidence}</div>
  {#if unlinked}<div class="mut">{owner.shared_name ? SHARED_NOTE : UNLINKED_NOTE}</div>{/if}
  {#if usage.length > 0}
    <div class="sub">사용 기록 <HelpTip item={HELP.usageSources} /></div>
    {#each usage as u}<div class="mut">{localDate(u.when)} · {u.source} · {u.why}</div>{/each}
  {/if}
  {#if !locations}
    <div class="mut">불러오는 중…</div>
  {:else}
    {#each groups as g (g.title)}
      {#if g.title}<div class="sub">{g.title}</div>{/if}
      {#each g.rows as l (l.node_id)}
        <div class="loc">
          <div class="locline">
            <button class="link path" title="폴더별 보기에서 열기" onclick={() => onpath(l.node_id)}>{l.path}</button>
            <span class="n">{formatBytes(l.bytes)}</span>
          </div>
          {#if owner.kind !== "system" && owner.kind !== "userfiles"}
            <div class="mut">{breakdown(l, unlinked)}</div>
            {#if !unlinked && l.removable > 0 && removableNote(l.removable_reasons)}
              <div class="mut note">지워도 되는 것: {removableNote(l.removable_reasons)}</div>
            {/if}
          {/if}
          {#if l.evidence && l.evidence !== owner.evidence}<div class="mut">근거: {l.evidence}</div>{/if}
        </div>
      {/each}
    {/each}
  {/if}
</div>

<style>
  .loc { padding: var(--space-1) 0; }
  .locline { display: flex; align-items: baseline; gap: var(--space-3); }
  .locline .path { flex: 1; min-width: 0; }
  .sub { margin-top: var(--space-2); font-weight: var(--fw-strong); }
  .note { font-size: var(--fs-caption); }
</style>
