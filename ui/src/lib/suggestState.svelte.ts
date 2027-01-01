// One source of truth for the 정리 제안 numbers: the summary line and the 정리 제안 tab both read `total`.
import type { SuggestionRow } from "./api";
import { grandTotal, groupSuggestions } from "./suggest";

class SuggestState {
  rows = $state<SuggestionRow[]>([]);
  dismissed = $state(new Set<string>());
  cleaned = $state<Record<string, number>>({});
  volumeRoot = $state(true);
  loaded = $state(false);

  // ⑤ has no base to compare against when only a folder was scanned (spec 5.4)
  groups = $derived(groupSuggestions(this.rows, this.dismissed, undefined, this.cleaned).filter((g) => this.volumeRoot || g.group !== "notice"));
  total = $derived(grandTotal(this.groups));

  // called after every scan; replaces everything, so nothing stale survives a rescan
  load(rows: SuggestionRow[], dismissed: string[], volumeRoot: boolean) {
    this.rows = rows;
    this.dismissed = new Set(dismissed);
    this.cleaned = {};
    this.volumeRoot = volumeRoot;
    this.loaded = true;
  }
  reset() { this.load([], [], true); this.loaded = false; }
}
export const suggestState = new SuggestState();
