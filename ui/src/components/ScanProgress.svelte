<script lang="ts">
  import { onMount } from "svelte";
  import { FINISHING, createEta, formatElapsed, formatEta, scanFraction, scanPercent } from "../lib/scanProgress";

  // used = volume used space (drive scan) or null (folder scan: no percent, no ETA)
  // finishing = the walk is over and the results are being put together (shown instead of a frozen ETA)
  let { root, files, bytes, used, startedAt, finishing = false }: { root: string; files: number; bytes: number; used: number | null; startedAt: number; finishing?: boolean } = $props();

  let now = $state(Date.now());
  onMount(() => {
    const t = setInterval(() => (now = Date.now()), 500);
    return () => clearInterval(t);
  });

  const eta = createEta();
  const elapsed = $derived(Math.max(0, now - startedAt));
  const pct = $derived(scanPercent(bytes, used, false, finishing));
  const left = $derived(finishing ? FINISHING : pct === null ? null : formatEta(eta(elapsed, scanFraction(bytes, used!))));
  const n = $derived(files.toLocaleString("ko-KR"));
</script>

<section class="scan" aria-label="스캔 진행">
  {#if pct !== null}<div class="pct" aria-hidden="true">{pct}%</div>{/if}
  {#if pct !== null}
    <div class="track" role="progressbar" aria-label="스캔 진행률" aria-valuemin="0" aria-valuemax="100" aria-valuenow={pct} aria-valuetext={`${pct}%, ${left}`}>
      <div class="fill" style:width="{pct}%"></div>
    </div>
  {:else}
    <div class="track indet" role="progressbar" aria-label="스캔 진행률" aria-valuetext={`파일 ${files.toLocaleString("ko-KR")}개 확인 중`}><div class="fill"></div></div>
  {/if}
  <p class="line">
    {#if pct !== null}{root} 스캔 중 · 파일 {n}개 · {left}
    {:else if finishing}파일 {n}개 · {FINISHING}
    {:else}파일 {n}개 확인 중… · {formatElapsed(elapsed / 1000)}{/if}
  </p>
  <p class="mut calm">파일을 읽기만 해요. 아무것도 지우거나 바꾸지 않아요.</p>
</section>

<style>
  .scan { display: flex; flex-direction: column; align-items: center; gap: var(--space-2); width: min(380px, 100%); margin: 24vh auto 0; text-align: center; }
  .pct { font-size: 28px; font-weight: var(--fw-strong); font-variant-numeric: tabular-nums; line-height: 1.2; }
  .track { width: 100%; height: 6px; overflow: hidden; background: var(--border); border-radius: var(--radius-full); }
  .fill { height: 100%; background: var(--accent); border-radius: var(--radius-full); transition: width 0.3s ease-out; }
  .indet .fill { width: 30%; animation: slide 1.4s ease-in-out infinite; }
  @keyframes slide { from { transform: translateX(-100%); } to { transform: translateX(334%); } }
  .line { margin: var(--space-1) 0 0; font-variant-numeric: tabular-nums; }
  .calm { margin: 0; }
  @media (prefers-reduced-motion: reduce) {
    .fill { transition: none; }
    .indet .fill { animation: none; width: 100%; background: var(--border-strong); }
  }
</style>
