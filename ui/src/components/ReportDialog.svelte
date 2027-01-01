<script lang="ts">
  import { openLogFolder } from "../lib/api";
  import { modal } from "../lib/modal";

  let { text, onclose }: { text: string; onclose: () => void } = $props();
  let box = $state<HTMLTextAreaElement>();
  let note = $state("");
  let folderError = $state("");

  async function copy() {
    try {
      await navigator.clipboard.writeText(text);
      note = "복사했어요";
    } catch {
      box?.focus();
      box?.select();
      note = "직접 선택해서 복사해 주세요";
    }
  }
  async function folder() {
    folderError = "";
    try { await openLogFolder(); } catch (e) { folderError = String(e); }
  }
</script>

<!-- mousedown on the scrim only: the box itself must stay selectable with the mouse -->
<div class="overlay" role="presentation" onmousedown={(e) => e.target === e.currentTarget && e.preventDefault()}>
  <div class="dlg" role="dialog" aria-modal="true" aria-labelledby="rd-title" tabindex="-1" use:modal={onclose}>
    <h2 id="rd-title">문제 알리기</h2>
    <p>이 내용은 인터넷으로 보내지 않아요. 복사해서 직접 보내 주세요.</p>
    <textarea bind:this={box} readonly rows="12" spellcheck="false" aria-label="보낼 내용">{text}</textarea>
    <p class="mut">폴더 이름이 들어 있어요. 보내기 전에 확인하세요.</p>
    <p class="mut">보낼 때는 [복사]한 내용이나 disk-god.log만 보내 주세요. actions.log에는 전체 경로가 있어요.</p>
    <p class="note" role="status">{note}</p>
    {#if folderError}<p class="warn" role="alert">{folderError}</p>{/if}
    <div class="btns">
      <button onclick={folder}>로그 폴더 열기</button>
      <span class="gap"></span>
      <button class="primary" data-initial onclick={copy}>복사</button>
      <button onclick={onclose}>닫기</button>
    </div>
  </div>
</div>

<style>
  textarea {
    box-sizing: border-box; width: 100%; margin: var(--space-2) 0; padding: var(--space-3) var(--space-4); resize: vertical;
    font: var(--fs-caption) / var(--lh) Consolas, "Cascadia Mono", var(--font); color: var(--text); background: var(--plate);
    border: 1px solid var(--border); border-radius: var(--radius-inner);
  }
  textarea:focus-visible { outline: var(--focus-ring); outline-offset: 1px; }
  .note { font-weight: var(--fw-medium); }
  .note:empty { margin: 0; } /* always mounted so the live region announces each message */
  .gap { flex: 1; }
</style>
