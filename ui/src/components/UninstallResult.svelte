<script lang="ts">
  import { onMount } from "svelte";
  import type { UninstallResult } from "../lib/api";
  import { strippedText, uninstallOutcomeText } from "../lib/suggest";

  let { name, method, result, scanBusy, onrecheck, onrescan, ondismiss, onbackups }: {
    name: string; method: string; result: UninstallResult; scanBusy: boolean;
    onrecheck: () => void; onrescan: () => void; ondismiss: () => void; onbackups: () => void;
  } = $props();
  let head: HTMLElement;
  onMount(() => head.focus());
</script>

<div class="panel" role="status">
  <b class="head" tabindex="-1" bind:this={head}>{name}</b>
  <div>{uninstallOutcomeText(result, method)}</div>
  {#if result.backup_failed.length}
    <ul class="mut">{#each result.backup_failed as f, i (i)}<li>{f.path} — {f.reason}</li>{/each}</ul>
  {/if}
  {#if result.stripped.length}<div class="mut cap">{strippedText(result.stripped)}</div>{/if}
  {#if result.backup_path}
    <div class="mut">설정 백업: {result.backup_path}</div>
    <div>다시 설치한 뒤 <button class="link" onclick={onbackups}>설정 백업</button> 탭에서 되돌릴 수 있어요</div>
  {/if}
  <div class="btns">
    {#if result.outcome !== "backup_failed" && result.outcome !== "uac_cancelled" && result.outcome !== "launch_failed"}<button onclick={onrecheck}>다시 확인</button>{/if}
    <button onclick={onrescan} disabled={scanBusy}>다시 스캔</button>
    <button onclick={ondismiss}>닫기</button>
  </div>
</div>

<style>
  .head { display: block; font-weight: var(--fw-strong); }
  ul { margin: var(--space-1) 0; padding-left: var(--space-4); max-height: 200px; overflow: auto; font-size: var(--fs-caption); word-break: break-all; }
  .cap { font-size: var(--fs-caption); }
  .btns { margin-top: var(--space-2); }
</style>
