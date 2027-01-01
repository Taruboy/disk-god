<script lang="ts">
  import { onMount } from "svelte";
  import { startScan, onProgress, listOwners, listUnclassified, listSuggestions, dismissedKeys, ancestorsOf, relaunchElevated, takeStartupScan, tourDone, setTourDone, reportText, type ScanSummary, type OwnerKind, type OwnerRow, type UnclassifiedView, type ScanProgress as Progress } from "./lib/api";
  import { FINISHING, formatEta, createEta, scanFraction, scanPercent } from "./lib/scanProgress";
  import { suggestState } from "./lib/suggestState.svelte";
  import { nav, clear, resetTo, drillTo, goTo, openPath } from "./lib/nav.svelte";
  import { unclassifiedCount } from "./lib/owners";
  import { TABS } from "./lib/help";
  import Summary from "./components/Summary.svelte";
  import ListView from "./components/ListView.svelte";
  import Treemap from "./components/Treemap.svelte";
  import OwnersView from "./components/OwnersView.svelte";
  import TabIntro from "./components/TabIntro.svelte";
  import Tour from "./components/Tour.svelte";
  import SuggestView from "./components/SuggestView.svelte";
  import BackupList from "./components/BackupList.svelte";
  import ScanProgress from "./components/ScanProgress.svelte";
  import ReportDialog from "./components/ReportDialog.svelte";

  let drive = $state("C:\\");
  let summary = $state<ScanSummary | null>(null);
  let error = $state("");
  let progress = $state<Progress | null>(null);
  let scanRoot = $state("");
  let startedAt = $state(0);
  let rescanEta = createEta();
  // rescan: the previous result stays on screen, so progress is one compact line in the status bar
  const progressText = $derived.by(() => {
    if (!progress) return "";
    const files = `파일 ${progress.files.toLocaleString("ko-KR")}개 확인 중…`;
    const pct = scanPercent(progress.bytes, progress.used, false, progress.finishing);
    if (progress.finishing) return pct === null ? FINISHING : `${pct}% · ${FINISHING}`;
    if (pct === null) return files;
    return `${pct}% · ${files} · ${formatEta(rescanEta(Date.now() - startedAt, scanFraction(progress.bytes, progress.used!)))}`;
  });
  let busy = $state(false);
  let adminBusy = $state(false);
  let cleaning = $state(false); // a cleanup is running: no scan, no tab change
  let view = $state<"list" | "treemap">("list");
  let tab = $state<"owners" | "folders" | "suggest" | "backups">("owners");
  let owners = $state<OwnerRow[]>([]);
  let unclassified = $state<UnclassifiedView | null>(null); // same scan as owners; set and cleared with it
  // 자세히 → 연결되지 않은 앱 데이터 / 분류 안 됨: switch to 주인별 and let OwnersView open, scroll to and flash that group
  let reveal = $state<{ kind: OwnerKind | "unclassified"; n: number } | null>(null);
  const hasUnlinked = $derived(owners.some((o) => o.kind === "unlinked"));
  const hasUnclassified = $derived(unclassifiedCount(unclassified) > 0);
  function show(kind: OwnerKind | "unclassified") { tab = "owners"; reveal = { kind, n: (reveal?.n ?? 0) + 1 }; }
  // 되찾을 수 있음 → 정리 제안: SuggestView rings the groups that add up to that number
  let reclaimReveal = $state(0);
  function showReclaim() { tab = "suggest"; reclaimReveal += 1; }
  // before the first scan only 설정 백업 works, so no other tab looks selected
  const cur = $derived(summary || tab === "backups" ? tab : null);
  // the start screen; the drive field and the scan button are the same elements there and in the sidebar, only placed elsewhere
  const start = $derived(!summary && !busy && tab !== "backups");
  const status = $derived(progress ? (summary ? progressText : `${scanRoot} 스캔 중…`)
    : summary ? `${summary.root_path} · ${new Date(summary.finished_at).toLocaleString("ko-KR")} 스캔` : "아직 스캔하지 않았어요");
  const statusPct = $derived(progress && summary ? scanPercent(progress.bytes, progress.used, false, progress.finishing) : null);
  // one scroll area serves every tab, so a tab starts at its top; a jump link scrolls on from there
  let main = $state<HTMLElement>();
  $effect(() => { void tab; if (main) main.scrollTop = 0; });

  // A program, not a page: the web view's own menu (back, reload, print) stays away, except where it means copy and paste,
  // and so do reload and print. A reload would throw the scan away.
  function onmenu(e: MouseEvent) {
    const el = e.target as Element, sel = getSelection();
    if (!el.closest("input, textarea") && !(sel?.toString() && sel.getRangeAt(0).intersectsNode(el))) e.preventDefault();
  }
  function onkey(e: KeyboardEvent) {
    if (e.key === "F5" || (e.ctrlKey && /^[rp]$/i.test(e.key))) e.preventDefault();
    // only <main> scrolls, so the scrolling keys go to it from the sidebar too
    const by = { ArrowDown: 40, ArrowUp: -40, PageDown: 0.9, PageUp: -0.9, Home: -1e9, End: 1e9 }[e.key];
    if (by === undefined || !main || (e.target as Element).closest?.("main, input, textarea, [role=dialog]") || document.querySelector('[aria-modal="true"]')) return;
    e.preventDefault();
    main.scrollBy({ top: Math.abs(by) < 1 ? by * main.clientHeight : by });
  }
  let tourOn = $state(false);
  let tourRun = $state(0); // bumps on every (re)start so the tour begins at step 1
  let tourChecked = false; // the saved flag is read once, after the first scan of this session

  async function scan() {
    const root = drive.trim();
    busy = true;
    error = "";
    progress = { files: 0, bytes: 0, used: null, finishing: false };
    reveal = null;
    reclaimReveal = 0;
    scanRoot = root;
    startedAt = Date.now();
    rescanEta = createEta();
    let un: (() => void) | undefined;
    try {
      un = await onProgress((p) => (progress = p));
      const s = await startScan(root);
      try {
        await resetTo({ id: s.root_id, name: s.root_path, allocated: s.scanned });
        // 분류 안 됨 is optional: if it fails, owners still show and the group and its link are simply absent
        let unErr: unknown = null;
        [owners, unclassified] = await Promise.all([listOwners(), listUnclassified().catch((e) => ((unErr = e), null))]);
        if (unErr) error = `분류 안 됨 목록을 불러오지 못했습니다 (${unErr})`;
        // fetch both first, then assign together so the keyed remount never sees a stale dismissed list
        const [sug, dis] = await Promise.all([listSuggestions(), dismissedKeys()]);
        suggestState.load(sug, dis, s.is_volume_root);
      } catch (e) {
        // the backend already holds the new scan; drop the old view so no stale ids stay on screen
        summary = null;
        owners = [];
        unclassified = null;
        suggestState.reset();
        clear();
        throw e;
      }
      summary = s;
      if (!tourChecked) {
        tourChecked = true;
        // a failed read counts as "not done"; the tour is optional, never block on it
        if (!(await tourDone().catch(() => false))) startTour();
      }
    } catch (e) { error = String(e); }
    finally { un?.(); progress = null; busy = false; }
  }

  const startTour = () => { tourRun += 1; tourOn = true; };
  function endTour() {
    tourOn = false;
    setTourDone(true).catch(() => {}); // a failed write only means the tour may show once more
  }
  const onhelp = startTour;
  // [문제 알리기]: works before a scan too (app info and recent errors only)
  let report = $state<string | null>(null);
  async function openReport() {
    try { report = await reportText(); } catch (e) { error = String(e); }
  }

  async function rescanAdmin() {
    if (adminBusy || !summary) return;
    error = "";
    adminBusy = true;
    try { await relaunchElevated(summary.root_path); } catch (e) { error = String(e); adminBusy = false; }
  }

  async function open(id: number, name: string, allocated: number) {
    try { await drillTo({ id, name, allocated }); error = ""; } catch (e) { error = String(e); }
  }
  async function crumb(i: number) {
    try { await goTo(i); error = ""; } catch (e) { error = String(e); }
  }

  async function openOwnerPath(nodeId: number) {
    try { await openPath(await ancestorsOf(nodeId)); tab = "folders"; error = ""; } catch (e) { error = String(e); }
  }

  onMount(async () => {
    if (import.meta.env.DEV) { // dev preview: ?tab=owners|folders|suggest|backups&view=treemap (see devMock.ts)
      const q = new URLSearchParams(location.search);
      tab = (q.get("tab") as typeof tab | null) ?? tab;
      if (q.get("view") === "treemap") view = "treemap";
    }
    try {
      const d = await takeStartupScan();
      if (d) { drive = d; await scan(); }
    } catch (e) { error = String(e); }
  });

  // 24 x 24 line icons, drawn here because the CSP allows no data: image
  const ICONS = {
    owners: "M4 4h6.5v6.5H4zM13.5 4H20v6.5h-6.5zM4 13.5h6.5V20H4zM13.5 13.5H20V20h-6.5z",
    folders: "M3.5 6.5v11a1.5 1.5 0 0 0 1.5 1.5h14a1.5 1.5 0 0 0 1.5-1.5v-8A1.5 1.5 0 0 0 19 8h-7L9.8 5H5a1.5 1.5 0 0 0-1.5 1.5z",
    suggest: "M11 6.5h9.5M11 12h9.5M11 17.5h9.5M3.5 6.5 5 8l2.8-3M3.5 12 5 13.5l2.8-3M3.5 17.5 5 19l2.8-3",
    backups: "M3.5 4.5h17V9h-17zM5 9v9.5A1.5 1.5 0 0 0 6.5 20h11a1.5 1.5 0 0 0 1.5-1.5V9M10 13h4",
    report: "M4 5h16v11.5h-8L7.5 20v-3.5H4zM12 8v3.5M12 13.6v.2",
    help: "M12 3.5a8.5 8.5 0 1 1 0 17 8.5 8.5 0 0 1 0-17zM9.7 9.6a2.4 2.4 0 1 1 3.5 2.2c-.8.4-1.2.9-1.2 1.8M12 16.3v.2",
  };
</script>

{#snippet icon(name: keyof typeof ICONS)}<svg class="ic" viewBox="0 0 24 24" aria-hidden="true"><path d={ICONS[name]} /></svg>{/snippet}

<svelte:window oncontextmenu={onmenu} onkeydown={onkey} />
{#if tourOn}{#key tourRun}<Tour folder={summary ? !summary.is_volume_root : false} ondone={endTour} />{/key}{/if}
<div class="app" class:start>
<h1 class="sr">disk-god</h1>
<div class="go">
  <label><span class="sr">드라이브</span>
    <input bind:value={drive} list="drives" size="5" spellcheck="false" />
    <datalist id="drives"><option value="C:\"></option><option value="D:\"></option></datalist>
  </label>
  <button class:primary={!summary} onclick={scan} disabled={busy || cleaning}>{summary ? "다시 스캔" : "스캔 시작"}</button>
</div>
<!-- before the first scan only 설정 백업 works; during it the tabs are a picture of themselves -->
<div class="tabs" role="group" aria-label="탭">
  {#each TABS as t (t.key)}
    {#if summary || !busy}
      <button class="item" data-tour={t.key} class:on={cur === t.key} aria-pressed={cur === t.key} title={t.label} disabled={cleaning || (!summary && t.key !== "backups")} onclick={() => (tab = t.key)}>{@render icon(t.key)}<span class="lb">{t.label}</span></button>
    {:else}<span class="item off" aria-hidden="true">{@render icon(t.key)}<span class="lb">{t.label}</span></span>{/if}
  {/each}
</div>
<div class="end">
  <button class="item" title="문제 알리기" onclick={openReport}>{@render icon("report")}<span class="lb">문제 알리기</span></button>
  {#if summary}<button class="item" title="도움말" onclick={onhelp}>{@render icon("help")}<span class="lb">도움말</span></button>{/if}
</div>
{#if start}
  <div class="ask">
    <h2>스캔할 드라이브를 골라 주세요</h2>
    <p class="mut">{drive.trim()} 전체를 읽어서 무엇이 공간을 쓰는지 보여줘요 (PC에 따라 수십 초에서 몇 분)</p>
  </div>
  <p class="mut calm">스캔은 파일을 읽기만 해요. 확인 없이 지우는 것은 없어요.</p>
{/if}
{#if cur && (summary || !busy)}<TabIntro tab={cur} />{/if}
{#if report !== null}<ReportDialog text={report} onclose={() => (report = null)} />{/if}
<main bind:this={main} hidden={start && !error}>
{#if error}<div class="error" role="alert">{error}</div>{/if}
{#if !summary && progress}<ScanProgress root={scanRoot} files={progress.files} bytes={progress.bytes} used={progress.used} {startedAt} finishing={progress.finishing} />{/if}
{#if summary}<Summary {summary} onrescan={rescanAdmin} busy={busy || adminBusy || cleaning} onunlinked={hasUnlinked && !cleaning ? () => show("unlinked") : undefined} onunclassified={hasUnclassified && !cleaning ? () => show("unclassified") : undefined} onreclaim={cleaning ? undefined : showReclaim} />{/if}
{#if cur === "backups" && (summary || !busy)}
  <BackupList disabled={busy} scanned={!!summary} onbusy={(on) => (cleaning = on)} onerror={(e) => (error = String(e))} />
{/if}
{#if summary}
  <div hidden={tab !== "owners"}>
    {#key owners}<OwnersView {owners} {unclassified} {reveal} onpath={openOwnerPath} onerror={(e) => (error = String(e))} />{/key}
  </div>
  <div hidden={tab !== "suggest"}>
    {#key suggestState.rows}<SuggestView {owners} onpath={openOwnerPath} onerror={(e) => (error = String(e))} onrescan={scan} scanBusy={busy} onrunning={(on) => (cleaning = on)} onbackups={() => (tab = "backups")} reveal={reclaimReveal} />{/key}
  </div>
  {#if tab === "folders"}
    <nav aria-label="경로"><span class="mut">경로:</span>
      {#each nav.stack as c, i (i)}
        {#if i}<span class="mut" aria-hidden="true">›</span>{/if}
        {#if i === nav.stack.length - 1}<b class="cur">{c.name}</b>
        {:else}<button class="link" onclick={() => crumb(i)}>{c.name}</button>{/if}
      {/each}
      <span class="toggle" role="group" aria-label="보기">
        <button class:on={view === "list"} aria-pressed={view === "list"} onclick={() => (view = "list")}>목록</button>
        <button class:on={view === "treemap"} aria-pressed={view === "treemap"} onclick={() => (view = "treemap")}>트리맵</button>
      </span>
    </nav>
    {#if view === "list"}
      <ListView items={nav.items} parent={nav.stack[nav.stack.length - 1]?.allocated ?? 0} onopen={open} />
    {:else}
      <Treemap items={nav.items} onopen={open} />
    {/if}
  {/if}
{/if}
</main>
<div class="status">
  {#if statusPct !== null}<span class="pbar" aria-hidden="true"><i style:width="{statusPct}%"></i></span>{/if}
  <span class="say">{status}</span>
  {#if summary?.elevated}<span class="adm">관리자 모드</span>{/if}
</div>
</div>

<style>
  /* The program's frame: sidebar, title row, scroll area, status bar. Only <main> scrolls.
     On the start screen the same grid gets rows in the middle, so the drive field stands there without being a second field. */
  .app { display: grid; height: 100vh; grid-template: "go bar" 52px "tabs main" 1fr "end main" auto "status status" 26px / 200px minmax(0, 1fr); }
  .app.start { grid-template: "tabs ." 1fr "tabs ask" auto "tabs go" auto "tabs calm" auto "end ." 1.3fr "status status" 26px / 200px minmax(0, 1fr); }
  .app::before { content: ""; grid-row: 1 / -2; grid-column: 1; background: var(--plate); border-right: 1px solid var(--border); }
  .sr { position: absolute; width: 1px; height: 1px; margin: 0; overflow: hidden; clip-path: inset(50%); white-space: nowrap; }

  .go { grid-area: go; display: flex; align-items: center; gap: 6px; padding: 0 var(--space-3) 0 var(--space-2); }
  .go input { width: 76px; }
  .go button { flex: 1; }
  .ask { grid-area: ask; padding: 0 var(--space-4); text-align: center; }
  .ask h2 { margin: 0 0 var(--space-1); font-size: 17px; font-weight: var(--fw-strong); }
  .ask p { margin: 0; }
  .calm { grid-area: calm; margin: 0; padding: 0 var(--space-4); font-size: 13px; text-align: center; }
  .start .go { justify-self: center; gap: var(--space-2); padding: var(--space-4) 0; }
  .start .go input { width: 88px; }
  .start .go button { flex: none; padding: 0 var(--space-4); }

  /* sidebar */
  .tabs { grid-area: tabs; display: flex; flex-direction: column; gap: 2px; padding: var(--space-1) var(--space-2); }
  .start .tabs { padding-top: var(--space-3); }
  .end { grid-area: end; align-self: end; display: flex; flex-direction: column; gap: 2px; padding: var(--space-2); }
  .item {
    box-sizing: border-box; display: flex; align-items: center; gap: 10px; width: 100%; height: 32px; padding: 0 10px; color: var(--text-muted);
    background: none; border: 0; border-radius: var(--radius-xs); box-shadow: none; font-weight: var(--fw-medium); text-align: left;
  }
  .item:not(:disabled):not(.off):hover { background: color-mix(in srgb, var(--text) 5%, transparent); color: var(--text); }
  /* cleanup running or no scan yet: the label fades (disabled controls are exempt from the text contrast rule) */
  .item:disabled, .item.off { color: var(--text-faint); background: none; }
  .item.on, .item.on:not(:disabled):hover { color: var(--text); background: color-mix(in srgb, var(--text) 9%, transparent); }
  .item.on:disabled { color: var(--text-muted); }
  .ic { flex: none; width: 17px; height: 17px; fill: none; stroke: currentColor; stroke-width: 1.7; stroke-linecap: round; stroke-linejoin: round; }

  main { grid-area: main; overflow: auto; padding: 0 20px 20px; scrollbar-width: thin; scrollbar-color: var(--border-strong) transparent; }
  .start main { grid-area: 1 / 2; padding-top: var(--space-4); }
  .error { margin-bottom: var(--space-3); padding: var(--space-2) var(--space-3); background: var(--danger); color: var(--on-danger); border-radius: var(--radius-sm); font-weight: var(--fw-medium); user-select: text; }

  .status { grid-area: status; display: flex; align-items: center; gap: var(--space-2); padding: 0 var(--space-3); background: var(--plate); border-top: 1px solid var(--border); color: var(--text-muted); font-size: var(--fs-caption); font-variant-numeric: tabular-nums; }
  .say { flex: 1; min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .pbar { flex: none; width: 120px; height: 4px; overflow: hidden; background: var(--border); border-radius: var(--radius-full); }
  .pbar i { display: block; height: 100%; background: var(--accent); }

  /* 폴더별: where you are, and list or treemap */
  nav { display: flex; flex-wrap: wrap; align-items: center; gap: var(--space-1) 6px; min-height: var(--control-h); margin-bottom: var(--space-2); }
  .cur { font-weight: var(--fw-strong); }
  .toggle { display: inline-flex; gap: 2px; margin-left: auto; padding: 2px; background: var(--surface); border-radius: var(--radius-sm); }
  .toggle button { height: 26px; padding: 0 10px; color: var(--text-muted); background: none; border: 0; border-radius: var(--radius-xs); box-shadow: none; }
  .toggle button:not(:disabled):hover { background: none; color: var(--text); }
  .toggle button.on, .toggle button.on:not(:disabled):hover { color: var(--text); background: var(--chip); box-shadow: var(--shadow-chip); }

  /* a narrow window: the sidebar shrinks to its icons and the drive field moves to the title row */
  @media (max-width: 880px) {
    .app { grid-template: "tabs bar go" 52px "tabs main main" 1fr "end main main" auto "status status status" 26px / 49px minmax(0, 1fr) auto; }
    .app.start { grid-template-columns: 49px minmax(0, 1fr); }
    .lb { position: absolute; width: 1px; height: 1px; overflow: hidden; clip-path: inset(50%); }
    .tabs, .start .tabs { padding-top: var(--space-2); }
    .app:not(.start) .go { padding: 0 20px 0 0; }
    .app:not(.start) .go button { flex: none; }
  }
</style>
