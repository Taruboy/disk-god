<script lang="ts">
  import type { ScanSummary } from "../lib/api";
  import { formatBytes, percent, usageBar } from "../lib/format";
  import { pct2 } from "../lib/owners";
  import { suggestState } from "../lib/suggestState.svelte";
  import { HELP, unexplainedHelp } from "../lib/help";
  import HelpTip from "./HelpTip.svelte";

  // jump links, given only when the target exists: onunlinked / onunclassified → that group in 주인별, onreclaim → 정리 제안
  let { summary: s, onrescan, busy, onunlinked, onunclassified, onreclaim }: {
    summary: ScanSummary; onrescan: () => void; busy: boolean; onunlinked?: () => void; onunclassified?: () => void; onreclaim?: () => void;
  } = $props();
  let open = $state(false);
  const bar = $derived(usageBar(s.used, s.total, suggestState.loaded ? suggestState.total : 0));
</script>

{#snippet more()}<button class="link more" aria-expanded={open} onclick={() => (open = !open)}>자세히</button>{/snippet}

<div class="stats" class:two={!s.is_volume_root} data-tour="summary">
  <div class="stat" class:disk={s.is_volume_root}>
    {#if s.is_volume_root}
      <span class="label">사용 중</span> <b>{formatBytes(s.used)}</b>
      <span class="of">전체 {formatBytes(s.total)}</span>
      <div class="bar" aria-hidden="true"><i style:width="{bar.rest}%"></i><i class="re" style:width="{bar.reclaim}%"></i></div>
    {:else}
      <span class="label">스캔한 크기</span> <b>{formatBytes(s.scanned)}</b>
      <span class="foot">{@render more()}</span>
    {/if}
  </div>
  <!-- the number follows its label in the text; the "?" comes last and is only drawn beside the label -->
  <div class="stat" class:jumps={onreclaim && suggestState.loaded && suggestState.total > 0}>
    {#if onreclaim && suggestState.loaded && suggestState.total > 0}
      <button class="link label cover" title="정리 제안에서 보기" onclick={onreclaim}>되찾을 수 있음</button>
    {:else}<span class="label">되찾을 수 있음</span>{/if}
    <b class="reclaim">{suggestState.loaded ? formatBytes(suggestState.total) : "계산 중…"}</b>
    <span class="tip"><HelpTip item={HELP.reclaimable} /></span>
    {#if onreclaim && suggestState.loaded && suggestState.total > 0}<span class="foot cue" aria-hidden="true">정리 제안 보기</span>{/if}
  </div>
  {#if s.is_volume_root}
    <div class="stat">
      <span class="label">원인 불명</span> <b>{formatBytes(s.unexplained)}</b>
      <span class="tip"><HelpTip item={unexplainedHelp({ skipped: s.skipped_count, elevated: s.elevated, mft: s.mft > 0 })} /></span>
      <span class="foot">사용 중인 공간의 {percent(s.unexplained, s.used)} · {@render more()}</span>
    </div>
  {/if}
</div>
{#if open}
  <div class="panel facts">
    {#if s.is_volume_root}
      <div>{#if onunclassified && s.unclassified > 0}<button class="link" title="주인별에서 보기" onclick={onunclassified}>분류 안 됨</button>{:else}분류 안 됨{/if} <b>{formatBytes(s.unclassified)}</b> <span class="mut">({pct2(s.unclassified, s.used)})</span> <HelpTip item={HELP.unclassified} /></div>
      <div>{#if onunlinked && s.unlinked > 0}<button class="link" title="주인별에서 보기" onclick={onunlinked}>연결되지 않은 앱 데이터</button>{:else}연결되지 않은 앱 데이터{/if} <b>{formatBytes(s.unlinked)}</b> <span class="mut">({pct2(s.unlinked, s.used)})</span> <HelpTip item={HELP.unlinked} /></div>
    {:else}
      <div>스캔 불가 <b>{formatBytes(s.unscannable)}</b> <HelpTip item={HELP.unscannable} /></div>
    {/if}
    {#if s.skipped_count > 0}<div>건너뛴 경로 <b>{s.skipped_count.toLocaleString("ko-KR")}개</b></div>{/if}
    {#if s.is_volume_root}
      {#if s.mft > 0}<div class="mut">측정됨: $MFT {formatBytes(s.mft)} (원인 불명에서 제외됨)</div>{/if}
      {#if !s.elevated}<div><button onclick={onrescan} disabled={busy}>관리자로 다시 스캔</button></div>{/if}
    {/if}
  </div>
{/if}

<style>
  /* one strip, three cells */
  .stats { display: grid; grid-template-columns: 1.5fr 1fr 1fr; margin-bottom: var(--space-3); background: var(--bg); border: 1px solid var(--border); border-radius: var(--radius-md); } /* the tour's ring follows the radius */
  .stats.two { grid-template-columns: 1fr 1fr; }
  .stat { position: relative; display: grid; grid-template-columns: auto 1fr; align-content: start; align-items: center; gap: 1px 6px; padding: 10px var(--space-4) var(--space-3); }
  .stat + .stat { border-left: 1px solid var(--border); }
  .label { grid-column: 1; grid-row: 1; min-height: 20px; color: var(--text-muted); font-size: 13px; font-weight: var(--fw-regular); }
  .tip { grid-column: 2; grid-row: 1; display: inline-flex; z-index: 1; justify-self: start; }
  .stat b { grid-column: 1 / -1; grid-row: 2; font-size: var(--fs-figure); font-weight: var(--fw-strong); letter-spacing: -0.02em; line-height: 1.3; font-variant-numeric: tabular-nums; }
  .disk b { grid-column: 1; }
  .of { grid-column: 2; grid-row: 2; align-self: end; padding-bottom: 3px; color: var(--text-muted); font-size: 13px; font-variant-numeric: tabular-nums; }
  .foot { grid-column: 1 / -1; color: var(--text-muted); font-size: 13px; }
  .bar { grid-column: 1 / -1; display: flex; height: 6px; margin-top: 7px; overflow: hidden; background: var(--border); border-radius: var(--radius-full); }
  .bar i { background: var(--accent); }
  .bar .re { background: var(--reclaim); }
  /* the whole cell is the button: its label's hit area covers the cell, the "?" stays above it */
  .stat .cover:hover { text-decoration: none; }
  .stat .cover::after { content: ""; position: absolute; inset: 0; }
  .stat .cover:focus-visible { outline: none; }
  .stat .cover:focus-visible::after { outline: var(--focus-ring); outline-offset: -3px; border-radius: var(--radius-sm); }
  .jumps:hover { background: var(--surface-hover); }
  .jumps:hover .cue { color: var(--text); }
  /* › after something that leads somewhere, ⌄ after something that opens in place (drawn: no data: image) */
  .cue::after, .more::after { content: ""; display: inline-block; width: 4px; height: 4px; margin: 0 2px 0 6px; border: solid currentColor; border-width: 0 1.4px 1.4px 0; transform: rotate(-45deg); vertical-align: 2px; }
  .more::after { transform: translateY(-1px) rotate(45deg); }
  .more[aria-expanded="true"]::after { transform: translateY(1px) rotate(-135deg); }
  .facts { display: grid; gap: var(--space-1); }
  .facts .link { text-decoration: underline; text-decoration-color: var(--border-strong); }
  .facts .link:hover { text-decoration-color: currentColor; }
  .facts b { font-weight: var(--fw-strong); font-variant-numeric: tabular-nums; }
  @media (max-width: 880px) { .stats { grid-template-columns: minmax(0, 1fr) auto auto; } .label { white-space: nowrap; } }
  @media (max-width: 620px) { .stat { padding-inline: var(--space-3); } .stat b { font-size: 17px; } .of { grid-column: 1 / -1; grid-row: 3; } }
</style>
