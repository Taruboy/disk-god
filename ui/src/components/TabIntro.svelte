<script lang="ts">
  import { TABS, TAB_INTRO, type TabKey } from "../lib/help";
  let { tab }: { tab: TabKey } = $props();
</script>

<div class="top">
  <h2>{TABS.find((t) => t.key === tab)!.label}</h2>
  <p class="mut">{TAB_INTRO[tab]}</p>
</div>

<style>
  .top { grid-area: bar; display: flex; align-items: baseline; gap: var(--space-3); min-width: 0; padding: 14px 20px 0; }
  h2 { flex: none; margin: 0; font-size: var(--fs-title); font-weight: var(--fw-strong); }
  p { min-width: 0; margin: 0; overflow: hidden; font-size: 13px; text-overflow: ellipsis; white-space: nowrap; }
</style>
