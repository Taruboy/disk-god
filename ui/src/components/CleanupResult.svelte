<script lang="ts">
  import { onMount } from "svelte";
  import type { ResultView } from "../lib/api";
  import { formatBytes } from "../lib/format";
  import { leftDirsText, skipReasonText, skipText } from "../lib/suggest";

  let { result, scanBusy, onrescan, ondismiss }: { result: ResultView; scanBusy: boolean; onrescan: () => void; ondismiss: () => void } = $props();
  let head: HTMLElement;
  onMount(() => head.focus());
  let showDetail = $state(false);
  const counts = $derived(result.items.reduce(
    (s, i) => ({
      in_use: s.in_use + i.skipped_counts.in_use, denied: s.denied + i.skipped_counts.denied,
      link: s.link + i.skipped_counts.link, virtual_disk: s.virtual_disk + i.skipped_counts.virtual_disk,
      other: s.other + i.skipped_counts.other,
    }),
    { in_use: 0, denied: 0, link: 0, virtual_disk: 0, other: 0 },
  ));
  const leftDirs = $derived(result.items.reduce((s, i) => s + i.left_dirs, 0));
  const skippedAny = $derived(result.skipped.length > 0 || Object.values(counts).some((n) => n > 0));
</script>

<div class="panel" role="status">
  <b class="head" tabindex="-1" bind:this={head}>정리 완료 — 확보 <span class="reclaim n">{formatBytes(result.freed)}</span></b>
  {#if result.stopped}<div>중지됨 — 그때까지 지운 것만 반영</div>{/if}
  {#if skippedAny}
    <div>{skipText(counts)}</div>
    <div class="mut">프로그램을 끄고 다시 하면 더 확보될 수 있습니다.</div>
    <button class="link" aria-expanded={showDetail} onclick={() => (showDetail = !showDetail)}>자세히</button>
    {#if showDetail}
      <ul class="mut">{#each result.skipped as s, i (i)}<li>{s.path} — {skipReasonText(s)}</li>{/each}</ul>
    {/if}
  {/if}
  {#if leftDirs > 0}<div class="mut">{leftDirsText(leftDirs)}</div>{/if}
  {#if result.log_error}<div class="danger">{result.log_error}</div>{/if}
  <div class="btns"><button onclick={onrescan} disabled={scanBusy}>다시 스캔</button><button onclick={ondismiss}>닫기</button></div>
</div>

<style>
  .head { display: block; font-weight: var(--fw-strong); }
  .head:focus-visible { outline-offset: 2px; }
  ul { margin: var(--space-1) 0; padding-left: var(--space-4); max-height: 200px; overflow: auto; font-size: var(--fs-caption); word-break: break-all; }
  .btns { margin-top: var(--space-2); }
</style>
