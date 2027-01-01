<script lang="ts">
  import type { RestorePreview } from "../lib/api";
  import { restoreOverwriteText, unwritableText } from "../lib/suggest";
  import { modal } from "../lib/modal";

  let { preview, busy, onconfirm, oncancel }: { preview: RestorePreview; busy: boolean; onconfirm: () => void; oncancel: () => void } = $props();
</script>

<div class="overlay" role="presentation" onmousedown={(e) => e.preventDefault()}>
  <div class="dlg" role="dialog" aria-modal="true" aria-labelledby="cr-title" tabindex="-1" use:modal={oncancel}>
    <h2 id="cr-title">설정을 복원하시겠습니까?</h2>
    <p class="subj"><b>{preview.name}</b> <span class="mut">· {preview.created_at}</span></p>
    <ul class="targets mut">{#each preview.targets as t (t.from)}<li>{t.to}</li>{/each}</ul>
    {#each preview.unwritable as u (u)}<p class="warn">{unwritableText(u)}</p>{/each}
    <p>게임·프로그램을 끈 상태에서 복원하세요</p>
    {#if preview.overwrite_files > 0}<p class="warn">{restoreOverwriteText(preview.overwrite_files)}</p>{/if}
    {#if preview.blocked}<p class="warn">{preview.blocked}</p>{/if}
    <div class="btns">
      <button class="destructive" onclick={onconfirm} disabled={busy || !!preview.blocked}>복원</button>
      <button data-initial onclick={oncancel}>취소</button>
    </div>
  </div>
</div>

<style>
  .subj b { font-weight: var(--fw-strong); }
  .targets { margin: var(--space-2) 0 var(--space-3); padding: var(--space-3) var(--space-4) var(--space-3) var(--space-8); background: var(--plate); border-radius: var(--radius-inner); font-size: var(--fs-caption); word-break: break-all; }
  .warn { font-weight: var(--fw-strong); }
</style>
