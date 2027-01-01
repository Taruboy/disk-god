<script lang="ts">
  import { listBackups, openBackupFolder, restorePreview, runRestore, type BackupRow, type RestorePreview, type RestoreResult } from "../lib/api";
  import { formatBytes } from "../lib/format";
  import { restoreDoneText } from "../lib/suggest";
  import ConfirmRestore from "./ConfirmRestore.svelte";
  import { HELP } from "../lib/help";
  import HelpTip from "./HelpTip.svelte";

  // scanned: restore resolves its targets from the current scan, so it needs one (the list itself does not)
  let { disabled, scanned, onbusy, onerror }: { disabled: boolean; scanned: boolean; onbusy: (on: boolean) => void; onerror: (e: unknown) => void } = $props();
  let list = $state<BackupRow[]>([]);
  let loaded = $state(false);
  const rows = $derived([...list].sort((a, b) => b.created_at.localeCompare(a.created_at))); // newest first
  let pv = $state<{ path: string; p: RestorePreview } | null>(null);
  let working = $state(false);
  let done = $state<RestoreResult | null>(null);

  const load = async () => { try { list = await listBackups(); } catch (e) { onerror(e); } finally { loaded = true; } };
  // the parent mounts this on every switch to the tab, so the list is always fresh
  load();

  async function ask(path: string) {
    if (working) return;
    working = true; done = null; onbusy(true);
    try { pv = { path, p: await restorePreview(path) }; }
    catch (e) { onerror(e); onbusy(false); }
    finally { working = false; }
  }
  const close = () => { if (!working) { pv = null; onbusy(false); } };
  async function confirm() {
    if (!pv || working) return;
    working = true;
    const path = pv.path;
    try { done = await runRestore(path); } catch (e) { onerror(e); }
    finally { working = false; pv = null; onbusy(false); load(); }
  }
</script>

<!-- the result sits above the list card, where 정리 제안 shows its results, not wedged between the card's head and rows -->
{#if done}
  <div class="panel" role="status">
    <b class="head">{restoreDoneText(done.files, done.failures.length)}</b>
    {#if done.failures.length}<ul class="mut">{#each done.failures as f, i (i)}<li>{f.path} — {f.reason}</li>{/each}</ul>{/if}
    <div class="btns"><button onclick={() => (done = null)}>닫기</button></div>
  </div>
{/if}
<section>
  <div class="gh">
    <span class="tr grp"><span class="name">설정 백업 ({rows.length})</span>{#if !scanned && rows.length}<span class="mut why">먼저 스캔해 주세요</span>{/if}</span>
    <HelpTip item={HELP.backups} />
  </div>
  {#if loaded && !rows.length}<p class="mut empty">아직 백업이 없어요. 정리 제안에서 게임·프로그램을 제거하면 설정을 먼저 백업해요.</p>{/if}
  {#each rows as b (b.path)}
    <div class="tr hov">
      {#if b.ok}
        <span class="name">{b.name}</span>
      {:else}
        <span class="name mut">읽을 수 없는 백업 · {b.name}</span>
      {/if}
      <span class="mut n">{b.created_at}</span>
      <span class="n size">{b.ok ? formatBytes(b.bytes) : ""}</span>
      <span class="acts">
        {#if b.ok}<button class="small" disabled={disabled || working || !scanned} title={scanned ? undefined : "먼저 스캔해 주세요"} onclick={() => ask(b.path)}>복원</button>{/if}
        <button class="small" disabled={working} onclick={() => openBackupFolder(b.path).catch(onerror)}>폴더 열기</button>
      </span>
    </div>
  {/each}
</section>
{#if pv}<ConfirmRestore preview={pv.p} busy={working} onconfirm={confirm} oncancel={close} />{/if}

<style>
  .why { margin-left: var(--space-3); font-weight: var(--fw-regular); }
  .empty { margin: var(--space-4); }
  .hov { width: calc(100% - 2 * var(--space-2)); min-height: 38px; margin: 0 var(--space-2); padding: 0 var(--space-2); }
  .gh + .hov { margin-top: var(--space-2); }
  .size { min-width: 72px; }
  .acts { display: flex; justify-content: flex-end; gap: var(--space-2); width: 208px; }
  @media (max-width: 620px) { .hov { flex-wrap: wrap; padding: var(--space-2); } .hov .name { flex-basis: 100%; } .acts { width: auto; margin-left: auto; } }
  .head { display: block; font-weight: var(--fw-strong); }
  ul { margin: var(--space-1) 0; padding-left: var(--space-4); font-size: var(--fs-caption); word-break: break-all; }
  .btns { margin-top: var(--space-2); }
</style>
