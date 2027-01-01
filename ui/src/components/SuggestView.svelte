<script lang="ts">
  import { ownerDetail, setDismissed, planCleanup, runCleanup, cancelCleanup, cleanedItems, onCleanupProgress, uninstallPreview, runUninstall, onUninstallPhase, stopWaiting, recheckUninstall, type UninstallPreview, type UninstallResult as UninstallRes, type LocationRow, type SuggestionRow, type OwnerRow, type PlanView, type ResultView } from "../lib/api";
  import { formatBytes } from "../lib/format";
  import { tick } from "svelte";
  import { canCheck, canUninstall, ownerKeyOf, otherRows, otherText, NO_METHOD, reasonText, recentMark, rowId, selectionSummary } from "../lib/suggest";
  import { HELP } from "../lib/help";
  import HelpTip from "./HelpTip.svelte";
  import { suggestState } from "../lib/suggestState.svelte";
  import ConfirmCleanup from "./ConfirmCleanup.svelte";
  import CleanupResult from "./CleanupResult.svelte";
  import ConfirmUninstall from "./ConfirmUninstall.svelte";
  import UninstallResult from "./UninstallResult.svelte";
  import OwnerDetail from "./OwnerDetail.svelte";
  import { reveal as revealAt } from "../lib/reveal";

  // reveal: bumped by the summary's 되찾을 수 있음 link; rings the groups that make up that total and focuses the first head
  let { owners, onpath, onerror, onrescan, onrunning, onbackups, scanBusy, reveal = 0 }: {
    owners: OwnerRow[];
    onpath: (nodeId: number) => void; onerror: (e: unknown) => void;
    onrescan: () => void; onrunning: (on: boolean) => void; onbackups: () => void; scanBusy: boolean; reveal?: number;
  } = $props();
  let heads: Record<string, HTMLButtonElement> = {};
  $effect(() => {
    if (!reveal) return;
    tick().then(() => {
      const hs = suggestState.groups.filter((g) => g.total > 0).map((g) => heads[g.group]).filter(Boolean);
      if (hs.length) revealAt(hs[0], hs.map((h) => h.closest("section")!));
    });
  });

  // rows, dismissed, cleaned and the total are shared with the summary line (suggestState)
  const rows = $derived(suggestState.rows);
  const dismissed = $derived(suggestState.dismissed);
  const cleaned = $derived(suggestState.cleaned);
  const groups = $derived(suggestState.groups);
  const others = $derived(otherRows(rows, dismissed));
  let showOther = $state(false);
  // groups start closed (the first view lists the categories); App remounts this per scan, so a rescan closes them again
  let opened = $state<Record<string, boolean>>({});
  let showSmall = $state<Record<string, boolean>>({});
  let showHidden = $state<Record<string, boolean>>({});
  let expanded = $state<Record<string, boolean>>({});
  let details = $state<Record<number, LocationRow[]>>({});

  // cleanup: idle -> (plan) -> confirm -> running -> idle (+ result). App remounts us per scan, so all of this resets on rescan.
  let checked = $state(new Set<string>());
  let phase = $state<"idle" | "planning" | "confirm" | "running">("idle");
  let plan = $state<PlanView | null>(null);
  let starting = $state(false);
  let result = $state<ResultView | null>(null);
  let cleanFiles = $state(0);
  let stopping = $state(false);
  let stopBtn = $state<HTMLButtonElement>();
  // uninstall: idle -> previewing -> confirm -> running -> idle (+ result)
  let uphase = $state<"idle" | "previewing" | "confirm" | "running">("idle");
  let upv = $state<{ row: SuggestionRow; p: UninstallPreview } | null>(null);
  let ures = $state<{ row: SuggestionRow; method: string; r: UninstallRes } | null>(null);
  let unote = $state<Record<string, string>>({});
  let uPhase = $state<"backup" | "uninstall">("uninstall");
  let uStopping = $state(false);
  let uStopBtn = $state<HTMLButtonElement>();
  const idle = $derived(phase === "idle" && uphase === "idle");
  const summaryOf = (g: string) => selectionSummary(rows.filter((r) => r.group === g), checked, cleaned, dismissed);

  function check(key: string, on: boolean) {
    const next = new Set(checked);
    if (on) next.add(key); else next.delete(key);
    checked = next;
  }
  async function startPlan(g: string) {
    if (phase !== "idle") return;
    const keys = rows.filter((r) => r.group === g && checked.has(r.key) && canCheck(r, cleaned, dismissed)).map((r) => r.key);
    if (!keys.length) return;
    phase = "planning";
    result = null;
    try { plan = await planCleanup(keys); phase = "confirm"; }
    catch (e) { phase = "idle"; onerror(e); }
  }
  function closeConfirm() { if (!starting) { plan = null; phase = "idle"; } }
  async function confirm() {
    if (!plan || starting) return;
    starting = true;
    const id = plan.id;
    cleanFiles = 0; stopping = false;
    phase = "running";
    onrunning(true);
    plan = null; // closes the dialog
    tick().then(() => stopBtn?.focus());
    let un: (() => void) | undefined;
    try {
      un = await onCleanupProgress((n) => (cleanFiles = n));
      result = await runCleanup(id);
    } catch (e) { onerror(e); } // mismatch / busy: shown, never retried
    finally {
      try { suggestState.cleaned = await cleanedItems(); } catch (e) { onerror(e); }
      checked = new Set([...checked].filter((k) => !(k in cleaned)));
      un?.(); starting = false; phase = "idle"; onrunning(false); }
  }
  async function stop() {
    stopping = true;
    try { await cancelCleanup(); } catch (e) { onerror(e); }
  }

  async function startUninstall(r: SuggestionRow) {
    if (!idle) return;
    uphase = "previewing"; ures = null; unote = {};
    try {
      const p = await uninstallPreview(ownerKeyOf(r));
      if (p.method === "none" || p.blocked) { unote[r.key] = p.blocked ?? NO_METHOD; uphase = "idle"; }
      else { upv = { row: r, p }; uphase = "confirm"; }
    } catch (e) { uphase = "idle"; onerror(e); }
  }
  function closeUninstall() { if (uphase === "confirm") { upv = null; uphase = "idle"; } }
  async function confirmUninstall(selected: number[]) {
    if (!upv || uphase !== "confirm") return;
    const { row, p } = upv;
    uStopping = false; uPhase = selected.length ? "backup" : "uninstall"; uphase = "running"; onrunning(true);
    upv = null;
    tick().then(() => uStopBtn?.focus());
    let un: (() => void) | undefined;
    try {
      un = await onUninstallPhase((ph) => (uPhase = ph));
      ures = { row, method: p.method, r: await runUninstall(p.id, ownerKeyOf(row), p.backup?.candidates.map((c) => c.sig) ?? [], selected) };
    }
    catch (e) { onerror(e); } // id/key mismatch, changed candidate list or busy: shown, never retried
    finally { un?.(); uphase = "idle"; onrunning(false); }
  }
  async function stopUninstallWait() {
    uStopping = true;
    try { await stopWaiting(); } catch (e) { onerror(e); }
  }
  async function recheck() {
    if (!ures) return;
    try { const o = await recheckUninstall(ownerKeyOf(ures.row)); ures = { ...ures, r: { ...ures.r, outcome: o } }; }
    catch (e) { onerror(e); }
  }

  const dismissWord = (g: string) => (g === "notice" ? "알림 끄기" : "추천하지 않기");
  const undoWord = (g: string) => (g === "notice" ? "알림 다시 켜기" : "다시 추천");

  const ownerOf = (r: SuggestionRow) => (r.owner_id == null || (r.group === "rebuildable" && !r.project) ? undefined : owners.find((o) => o.id === r.owner_id));

  async function toggleRow(r: SuggestionRow) {
    const id = rowId(r);
    expanded[id] = !expanded[id];
    const o = ownerOf(r);
    if (expanded[id] && o && !details[o.id]) {
      try { details[o.id] = await ownerDetail(o.id); } catch (e) { expanded[id] = false; onerror(e); }
    }
  }
  async function dismiss(key: string, on: boolean) {
    try {
      const notice = await setDismissed(key, on);
      const next = new Set(dismissed);
      if (on) next.add(key); else next.delete(key);
      suggestState.dismissed = next;
      if (notice) onerror(notice); // applied on screen, just not saved
    } catch (e) { onerror(e); }
  }
</script>

{#snippet row(r: SuggestionRow, hiddenRow: boolean)}
  <div class="item">
    <div class="line hov">
      <span class="chkcol">
        {#if canCheck(r, cleaned, dismissed) && !hiddenRow}
          <input type="checkbox" aria-label="{r.name} 선택" checked={checked.has(r.key)} disabled={!idle} onchange={(e) => check(r.key, e.currentTarget.checked)} />
        {/if}
      </span>
      <button class="main" aria-expanded={!!expanded[rowId(r)]} onclick={() => toggleRow(r)}>
        <span class="name"><span class="caret" aria-hidden="true"></span>{r.name}</span>
        <span class="n">{formatBytes(r.bytes)}</span>
      </button>
      <span class="acts">
        {#if r.group === "unknown"}
          <!-- 확인 불가: only [제거…] below, no 추천하지 않기 -->
        {:else if hiddenRow}
          <button class="small quiet" disabled={!idle} aria-label="{r.name} {undoWord(r.group)}" onclick={() => dismiss(r.key, false)}>{undoWord(r.group)}</button>
        {:else}
          <button class="small quiet" disabled={!idle} aria-label="{r.name} {dismissWord(r.group)}" onclick={() => dismiss(r.key, true)}>{dismissWord(r.group)}</button>
        {/if}
        {#if canUninstall(r) && !hiddenRow}
          <button class="small" disabled={!idle} aria-label="{r.name} 제거" onclick={() => startUninstall(r)}>제거…</button>
        {/if}
      </span>
    </div>
    {#if r.group !== "unknown"}
      {@const mark = recentMark(r)}
      <!-- the recent mark leads the line in the caution colour so it stands out while scanning the list -->
      <div class="mut why">{#if mark}<span class="warn">{mark}</span>{reasonText(r).slice(mark.length)}{:else}{reasonText(r)}{/if}</div>
    {/if}
    {#if r.key in cleaned}<div class="why reclaim">정리됨 {formatBytes(cleaned[r.key])}</div>
    {:else if (r.group === "removable" || r.group === "rebuildable") && !r.deletable && r.blocked}<div class="mut why">{r.blocked}</div>{/if}
    {#if canUninstall(r) && !hiddenRow && unote[r.key]}<div class="mut why">{unote[r.key]}</div>{/if}
    {#if expanded[rowId(r)]}
      {@const o = ownerOf(r)}
      {#if o}
        <OwnerDetail owner={o} locations={details[o.id]} onpath={(id) => idle && onpath(id)} />
      {:else}
        <div class="detail"><button class="link path" disabled={!idle} title="폴더별 보기에서 열기" onclick={() => onpath(r.node_id)}>{r.name}</button></div>
      {/if}
    {/if}
  </div>
{/snippet}

{#if Object.keys(cleaned).length}<div class="mut note">정리한 내용은 다시 스캔하면 반영됩니다</div>{/if}
{#if phase === "running"}
  <div class="panel strip" role="status">
    <span class="grow n">{cleanFiles.toLocaleString("ko-KR")}개 지우는 중…</span>
    <button bind:this={stopBtn} onclick={stop} disabled={stopping}>중지</button>
  </div>
{/if}
{#if uphase === "running"}
  <div class="panel strip" role="status">
    {#if uPhase === "backup"}
      <span class="grow">설정 백업 중…</span>
    {:else}
      <span class="grow">제거 프로그램 실행 중… 창에서 진행하세요</span>
      <button bind:this={uStopBtn} onclick={stopUninstallWait} disabled={uStopping}>기다리지 않기</button>
    {/if}
  </div>
{/if}
{#if ures}<UninstallResult name={ures.row.name} method={ures.method} result={ures.r} {scanBusy} onrecheck={recheck} {onrescan} ondismiss={() => (ures = null)} {onbackups} />{/if}
{#if upv && uphase === "confirm"}<ConfirmUninstall preview={upv.p} busy={false} onconfirm={confirmUninstall} oncancel={closeUninstall} />{/if}
{#if result}<CleanupResult {result} {scanBusy} {onrescan} ondismiss={() => (result = null)} />{/if}
{#if plan && (phase === "confirm" || starting)}
  <ConfirmCleanup {plan} busy={starting} onconfirm={confirm} oncancel={closeConfirm} />
{/if}
{#if !suggestState.volumeRoot}<div class="mut note">폴더만 스캔한 결과라 Windows 항목과 일부 캐시는 빠져 있을 수 있습니다.</div>{/if}

{#each groups as g (g.group)}
  <section data-group={g.group}>
    <div class="head">
      <button class="kind" bind:this={heads[g.group]} aria-expanded={!!opened[g.group]} onclick={() => (opened[g.group] = !opened[g.group])}>
        <span class="name"><span class="caret" aria-hidden="true"></span>{g.title}{#if g.items.length + g.small.count} <span class="mut cnt">{g.items.length + g.small.count}개</span>{/if}</span><span class="n">{#if g.group !== "notice"}{formatBytes(g.bytes)}{/if}</span>
      </button>
      <!-- the "?" closes every head, so it sits on one edge whether or not the group has a cleanup button -->
      <span class="acts">
        {#if g.group === "removable" || g.group === "rebuildable"}
          {@const sel = summaryOf(g.group)}
          <button class="primary small" disabled={!idle || sel.count === 0} onclick={() => startPlan(g.group)}>선택 항목 정리 ({sel.count}개, {formatBytes(sel.bytes)})</button>
        {/if}
        <HelpTip item={HELP[g.group as keyof typeof HELP]} />
      </span>
    </div>
    {#if opened[g.group]}
      {#each g.items as r (rowId(r))}{@render row(r, false)}{/each}
      {#if g.small.count > 0}
        <button class="link more" aria-expanded={!!showSmall[g.group]} onclick={() => (showSmall[g.group] = !showSmall[g.group])}>
          기타 {g.small.count}개 ({formatBytes(g.small.bytes)})
        </button>
        {#if showSmall[g.group]}{#each g.small.items as r (rowId(r))}{@render row(r, false)}{/each}{/if}
      {/if}
      {#if g.hidden.length > 0}
        <button class="link more" aria-expanded={!!showHidden[g.group]} onclick={() => (showHidden[g.group] = !showHidden[g.group])}>
          {g.group === "notice" ? "알림 끈" : "추천하지 않기 한"} 항목 ({g.hidden.length})
        </button>
        {#if showHidden[g.group]}{#each g.hidden as r (rowId(r))}{@render row(r, true)}{/each}{/if}
      {/if}
    {/if}
  </section>
{/each}

{#if others.length}
  <section>
    <div class="gh">
      <button class="tr grp" aria-expanded={showOther} onclick={() => (showOther = !showOther)}><span class="name"><span class="caret" aria-hidden="true"></span>그 밖의 게임·프로그램 ({others.length})</span></button>
      <HelpTip item={HELP.other} />
    </div>
    {#if showOther}
      {#each others as r (rowId(r))}
        <div class="item">
          <div class="line hov other">
            <span class="name">{r.name} <span class="mut">{otherText(r)}</span></span>
            <span class="n">{formatBytes(r.bytes)}</span>
            <span class="acts"><button class="small" disabled={!idle} aria-label="{r.name} 제거" onclick={() => startUninstall(r)}>제거…</button></span>
          </div>
          {#if unote[r.key]}<div class="mut why">{unote[r.key]}</div>{/if}
        </div>
      {/each}
    {/if}
  </section>
{/if}


<style>
  section { --acts: 236px; } /* fits [선택 항목 정리 (12개, 12.34 GB)] and the "?" */
  .note { margin-bottom: var(--space-2); }
  .grow { flex: 1; }
  /* sticky: [선택 항목 정리] stays in reach while the user ticks rows further down the group */
  .head { position: sticky; top: 0; z-index: 1; display: flex; align-items: center; gap: var(--space-2); min-height: var(--head-h); padding-right: var(--space-4); background: var(--bg); }
  .head:not(:last-child) { box-shadow: 0 1px 0 var(--border); }
  .head:hover { background: var(--surface-hover); }
  button.kind {
    display: flex; flex: 1; align-items: center; gap: var(--space-2); min-width: 0; height: var(--head-h); padding: 0 0 0 var(--space-4);
    border: 0; border-radius: 0; background: none; box-shadow: none; font-weight: var(--fw-strong); text-align: left;
  }
  button.kind:focus-visible { outline-offset: -2px; }
  /* rows can have several lines, so a hairline between them stays */
  .item { margin: 0 var(--space-2); padding: 3px 0; }
  .item + .item, .item + .more { border-top: 1px solid var(--border); }
  .line { display: flex; align-items: center; gap: var(--space-2); min-height: 34px; padding: 0 var(--space-2); border-radius: var(--radius-xs); }
  .line.other { padding-left: 42px; }
  .chkcol { display: flex; align-items: center; justify-content: center; flex: none; width: var(--space-6); }
  button.main {
    display: flex; flex: 1; align-items: center; gap: var(--space-2); min-width: 0; height: 34px; padding: 0;
    border: 0; border-radius: var(--radius-xs); background: none; box-shadow: none; text-align: left;
  }
  button.main:focus-visible { outline-offset: -2px; }
  /* fixed action column so every size (rows and group totals) ends on the same edge: 16 + --acts + 8 from the card */
  .acts { display: flex; flex: none; align-items: center; justify-content: flex-end; gap: var(--space-2); min-width: var(--acts); }
  /* details start under the row's name and their sizes end on the same edge; the box itself has 28 on the right (margin 8 + pad 20) */
  .item :global(.detail) { margin-left: 68px; margin-right: var(--space-2); }
  .item :global(.locline) { padding-right: calc(var(--acts) - 12px); }
  .why { padding: 0 var(--space-2) 2px 68px; font-size: 13px; } /* line pad 8 + checkbox col 24 + gap 8 + caret 28 */
  .more { display: block; width: calc(100% - 2 * var(--space-2)); min-height: var(--row-h); margin: 0 var(--space-2); padding-left: 40px; }
  /* a narrow window: the buttons go under the name instead of squeezing it out */
  @media (max-width: 620px) {
    section { --acts: 100%; }
    .head, .line { flex-wrap: wrap; row-gap: 0; }
    .head { padding: 0 var(--space-4) var(--space-2) 0; }
    button.kind { flex-basis: 100%; }
    button.main { flex-basis: calc(100% - 32px); }
    .line.other { padding-left: 42px; }
    .item :global(.detail) { margin-left: var(--space-2); }
    .item :global(.locline) { padding-right: 0; }
  }
</style>
