<script lang="ts">
  import { untrack } from "svelte";
  import type { UninstallPreview } from "../lib/api";
  import { formatBytes } from "../lib/format";
  import { bigBackup, candLabel, checkedTotal, confirmLabel, downloadText, excludedText, NO_BACKUP, NO_BACKUP_CHECKED } from "../lib/suggest";
  import { modal } from "../lib/modal";

  let { preview, busy, onconfirm, oncancel }: { preview: UninstallPreview; busy: boolean; onconfirm: (selected: number[]) => void; oncancel: () => void } = $props();

  const cands = $derived(preview.backup?.candidates ?? []);
  // initial state = each row's default; the user's later changes stay in this component
  let checked = $state(new Set<number>(untrack(() => (preview.backup?.candidates ?? []).filter((c) => c.checked).map((c) => c.id))));
  const toggle = (id: number, on: boolean) => { const n = new Set(checked); if (on) n.add(id); else n.delete(id); checked = n; };
  const total = $derived(checkedTotal(cands, checked));
  const hasCands = $derived(cands.length > 0);
  const noneChecked = $derived(hasCands && checked.size === 0);
</script>

<div class="overlay" role="presentation" onmousedown={(e) => e.preventDefault()}>
  <div class="dlg" role="dialog" aria-modal="true" aria-labelledby="cu-title" tabindex="-1" use:modal={oncancel}>
    <h2 id="cu-title">정말로 제거하시겠습니까?</h2>
    <p class="subj"><b>{preview.name}</b> <span class="n">{formatBytes(preview.bytes)}</span></p>
    {#if preview.backup && hasCands}
      <p>
        1. 설정 백업 → {preview.backup.dest}
        <span class:danger={bigBackup(total)}>({formatBytes(total)}{bigBackup(total) ? " — 큰 백업입니다" : ""})</span>
      </p>
      <ul class="cands">
        {#each cands as c (c.id)}
          <li>
            <label>
              <input type="checkbox" checked={checked.has(c.id)} onchange={(e) => toggle(c.id, e.currentTarget.checked)} />
              <span class="path">{candLabel(c, preview.backup?.home)}</span> <span class="mut n">({formatBytes(c.bytes)})</span>
              {#if c.reason}<span class="mut"> — {c.reason}</span>{/if}
            </label>
          </li>
        {/each}
      </ul>
      {#if noneChecked}<p class="warn">{NO_BACKUP_CHECKED}</p>{/if}
    {:else}
      <p class="warn">{NO_BACKUP}</p>
    {/if}
    {#if preview.backup?.excluded.length}<p class="mut">{excludedText(preview.backup.excluded)}</p>{/if}
    <p>{hasCands && !noneChecked ? "2. " : ""}{preview.method_label}을 실행합니다. 창에서 직접 진행하세요.</p>
    {#if preview.elevated}<p class="mut">관리자 모드라 UAC 창 없이 실행됩니다</p>{/if}
    <p class="mut">{downloadText(preview.download_bytes, hasCands && !noneChecked)}</p>
    <p class="mut">제거 뒤 남는 데이터(AppData 등)는 지우지 않습니다.</p>
    <div class="btns">
      <button class="destructive" onclick={() => onconfirm([...checked])} disabled={busy}>{confirmLabel(hasCands, checked.size)}</button>
      <button data-initial onclick={oncancel}>취소</button>
    </div>
  </div>
</div>

<style>
  .subj b { font-weight: var(--fw-strong); }
  .cands { margin: 0 0 var(--space-3); padding: var(--space-1) var(--space-4); list-style: none; background: var(--plate); border-radius: var(--radius-inner); }
  .cands li + li { border-top: 1px solid var(--border); }
  .cands label { display: flex; align-items: center; flex-wrap: wrap; align-content: center; gap: 0 var(--space-2); min-height: var(--row-h); padding: var(--space-1) 0; box-sizing: border-box; cursor: pointer; }
  .path { word-break: break-all; }
  p { word-break: break-all; }
  .warn { font-weight: var(--fw-strong); }
</style>
