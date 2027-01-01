<script lang="ts">
  import { onMount, tick } from "svelte";
  import type { PlanView } from "../lib/api";
  import { formatBytes } from "../lib/format";
  import { onedriveWarning, recentWarning } from "../lib/suggest";

  let { plan, busy, onconfirm, oncancel }: { plan: PlanView; busy: boolean; onconfirm: () => void; oncancel: () => void } = $props();
  let dialog: HTMLDivElement;
  let cancelBtn: HTMLButtonElement;
  let showRejected = $state(false);

  onMount(() => {
    const opener = document.activeElement as HTMLElement | null;
    cancelBtn.focus();
    // after the state update, so a re-enabled opener can take focus
    return () => { tick().then(() => opener?.isConnected && opener.focus()); };
  });

  function key(e: KeyboardEvent) {
    if (e.key === "Escape") { e.preventDefault(); oncancel(); return; }
    if (e.key !== "Tab") return;
    const f = [...dialog.querySelectorAll<HTMLElement>("button:not([disabled])")];
    if (!f.length) { e.preventDefault(); return; }
    const first = f[0], last = f[f.length - 1], cur = document.activeElement;
    if (e.shiftKey && (cur === first || !dialog.contains(cur))) { e.preventDefault(); last.focus(); }
    else if (!e.shiftKey && (cur === last || !dialog.contains(cur))) { e.preventDefault(); first.focus(); }
  }
</script>

<svelte:window onkeydown={key} />

<div class="overlay" role="presentation" onmousedown={(e) => e.preventDefault()}>
  <div class="dlg" role="dialog" aria-modal="true" aria-labelledby="cc-title" tabindex="-1" bind:this={dialog}>
    <h2 id="cc-title">정말로 삭제하시겠습니까?</h2>
    <ul class="items">
      {#each plan.items as i (i.key)}
        <li>
          <div class="it"><b class="name">{i.name}</b><span class="n">{formatBytes(i.expected_bytes)}</span></div>
          <div class="mut">{i.group === "rebuildable" ? "폴더 통째" : `폴더 ${i.dirs.toLocaleString("ko-KR")}개, 파일 ${i.files.toLocaleString("ko-KR")}개`}</div>
          {#if i.recent_days != null}<div class="warn">{recentWarning(i.recent_days)}</div>{/if}
          {#if i.onedrive}<div class="danger">{onedriveWarning()}</div>{/if}
        </li>
      {/each}
    </ul>
    {#if plan.rejected.length}
      <button class="link" aria-expanded={showRejected} onclick={() => (showRejected = !showRejected)}>
        {plan.rejected.length}개 경로는 안전 검사에서 빠졌습니다
      </button>
      {#if showRejected}<ul class="rej mut">{#each plan.rejected as r, n (n)}<li>{r.path} — {r.reason}</li>{/each}</ul>{/if}
    {/if}
    <p class="sum"><b>확보 예상: <span class="n">{formatBytes(plan.expected_bytes)}</span></b> <span class="mut">지우기 직전 검사로 줄어들 수 있습니다</span></p>
    <p class="danger">되돌릴 수 없음 (프로그램·빌드 도구가 다시 만듭니다)</p>
    <p>사용 중이라 지울 수 없는 파일은 건너뜁니다.</p>
    <!-- Windows order: the action, then 취소 at the far edge; focus still starts on 취소 -->
    <div class="btns">
      <button class="destructive" onclick={onconfirm} disabled={busy || plan.items.length === 0}>삭제</button>
      <button bind:this={cancelBtn} onclick={oncancel}>취소</button>
    </div>
  </div>
</div>

<style>
  .items { margin: 0 0 var(--space-3); padding: 6px var(--space-4); list-style: none; background: var(--plate); border-radius: var(--radius-inner); }
  .items li { padding: 10px 0; }
  .items li + li { border-top: 1px solid var(--border); }
  .it { display: flex; align-items: center; gap: var(--space-3); min-height: 20px; }
  .it b { font-weight: var(--fw-strong); }
  .rej { margin: var(--space-1) 0; padding-left: var(--space-4); font-size: var(--fs-caption); word-break: break-all; }
  .sum b { font-weight: var(--fw-strong); }
  /* caution (recent work) stays orange but carries the Label weight, like the uninstall/restore warnings; OneDrive is red: the delete reaches other devices */
  .warn { font-weight: var(--fw-strong); }
</style>
