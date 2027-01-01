import { invoke as tauriInvoke } from "@tauri-apps/api/core";
import { listen as tauriListen } from "@tauri-apps/api/event";

// Dev preview in a plain browser: fake backend from devMock.ts. `import.meta.env.DEV` is false in a build, so the branch and the module drop out.
const mock = import.meta.env.DEV && import.meta.env.MODE !== "test" && typeof window !== "undefined" && !("__TAURI_INTERNALS__" in window)
  ? import("./devMock") : null;
// A failed command leaves one line in disk-god.log. The log call goes straight to tauriInvoke (no recursion), its own
// failure is ignored, and the caller still gets the original error. The dev mock logs nothing.
const logged = <T>(cmd: string, args?: Record<string, unknown>): Promise<T> =>
  tauriInvoke<T>(cmd, args).catch((e: unknown) => {
    tauriInvoke("log_ui_error", { cmd, msg: String(e) }).catch(() => {});
    throw e;
  });
const invoke = <T>(cmd: string, args?: Record<string, unknown>): Promise<T> => (mock ? mock.then((m) => m.invoke<T>(cmd, args)) : logged<T>(cmd, args));
const listen = <T>(event: string, cb: (e: { payload: T }) => void) => (mock ? mock.then((m) => m.listen(event, cb)) : tauriListen<T>(event, cb));

export interface ScanSummary {
  root_id: number; root_path: string; total: number; used: number; scanned: number;
  unscannable: number; skipped_count: number; finished_at: string;
  mft: number; unexplained: number; is_volume_root: boolean; elevated: boolean;
  unclassified: number; unlinked: number; inventory_warnings: number;
}
export interface NodeView {
  id: number; name: string; is_dir: boolean; logical: number; allocated: number;
  has_children: boolean; kind: "file" | "dir" | "link" | "denied";
  system: { label: string; note: string } | null; virtual_row: boolean;
}
export interface Crumb { id: number; name: string; allocated: number }

export const startScan = (root: string) => invoke<ScanSummary>("start_scan", { root });
export const listChildren = (id: number) => invoke<NodeView[]>("list_children", { id });
export const relaunchElevated = (root: string) => invoke<void>("relaunch_elevated", { root });
export const takeStartupScan = () => invoke<string | null>("take_startup_scan");
/** used = percent basis (volume used space minus $MFT) when scanning a whole drive, else null; finishing = walk done, results being put together. */
export interface ScanProgress { files: number; bytes: number; used: number | null; finishing: boolean }
export const onProgress = (cb: (p: ScanProgress) => void) =>
  listen<ScanProgress>("scan-progress", (e) => cb(e.payload));

export type OwnerKind = "game" | "program" | "devcache" | "system" | "userfiles" | "unlinked";
export interface OwnerRow {
  id: number; kind: OwnerKind; name: string; evidence: string;
  bytes: number; removable: number; user_data: number;
  last_used: number | null; last_source: "Steam" | "게임 바" | "시작 메뉴" | null; playtime_min: number | null;
  shared_name: boolean;
}
export interface LocationRow {
  node_id: number; path: string; bytes: number; removable: number; user_data: number; virtual_disk: number;
  removable_reasons: [string, number][]; in_install_dir: boolean; evidence: string;
}
export const listOwners = () => invoke<OwnerRow[]>("list_owners");
export const ownerDetail = (id: number) => invoke<LocationRow[]>("owner_detail", { id });
// 분류 안 됨: the top 20 maximal unowned nodes of this scan, plus the rest as one line; never an Owner, so no actions
export type UnclassifiedRow = { node_id: number; path: string; loose_files: boolean; bytes: number; files: number; modified: number | null };
export type UnclassifiedView = { items: UnclassifiedRow[]; rest_count: number; rest_bytes: number };
export const listUnclassified = () => invoke<UnclassifiedView>("list_unclassified");
export const ancestorsOf = (nodeId: number) => invoke<Crumb[]>("ancestors_of", { nodeId });

export type SuggestGroupKey = "removable" | "rebuildable" | "setting" | "stale" | "unknown" | "notice" | "other";
export interface SuggestionRow {
  key: string; name: string; bytes: number; counted: boolean; recent: boolean; node_id: number; owner_id: number | null; last_used_unix: number | null;
  group: SuggestGroupKey; reasons: [string, number][]; tool: string | null; project: boolean;
  idle_days: number | null; lose: string | null; how: string | null;
  days: number | null; source: string | null; start_menu_only: boolean; playtime_min: number | null;
  relaunch: string | null; never: boolean; share: number | null;
  deletable: boolean; blocked: string | null;
}
export interface UsageRow { source: string; when: number; why: string }
export const ownerUsage = (id: number) => invoke<UsageRow[]>("owner_usage", { id });
export const listSuggestions = () => invoke<SuggestionRow[]>("list_suggestions");
export const dismissedKeys = () => invoke<string[]>("dismissed_keys");
export const setDismissed = (key: string, dismissed: boolean) => invoke<string | null>("set_dismissed", { key, dismissed });

export interface PlanItem {
  key: string; name: string; group: string; expected_bytes: number; files: number; dirs: number;
  recent_days: number | null; onedrive: boolean; rejected: number;
}
export interface PlanView { id: number; items: PlanItem[]; expected_bytes: number; rejected: { path: string; item_key: string; reason: string }[] }
export interface SkipCounts { in_use: number; denied: number; link: number; virtual_disk: number; other: number }
export interface ResultView {
  freed: number; stopped: boolean; log_error: string | null;
  items: { key: string; freed: number; files_deleted: number; left_dirs: number; skipped_counts: SkipCounts }[];
  skipped: { path: string; reason: string; detail: string }[];
}
export const planCleanup = (keys: string[]) => invoke<PlanView>("plan_cleanup", { keys });
export const runCleanup = (id: number) => invoke<ResultView>("run_cleanup", { id });
export const cancelCleanup = () => invoke<void>("cancel_cleanup");
export const cleanedItems = () => invoke<Record<string, number>>("cleaned_items");
export const onCleanupProgress = (cb: (files: number) => void) =>
  listen<{ files: number }>("cleanup-progress", (e) => cb(e.payload.files));

export interface BackupCand { id: number; sig: string; path: string; kind: "dir" | "file" | "group"; count: number | null; bytes: number; checked: boolean; reason: string | null }
export interface UninstallPreview {
  id: number; name: string; bytes: number; method: "command" | "steam" | "windows_apps" | "none"; method_label: string;
  backup: { dest: string; home: string | null; candidates: BackupCand[]; excluded: { name: string; bytes: number }[] } | null;
  download_bytes: number | null; elevated: boolean; blocked: string | null;
}
export type UninstallOutcome = "gone" | "left" | "unknown" | "launched" | "uac_cancelled" | "backup_failed" | "launch_failed";
export interface UninstallResult {
  outcome: UninstallOutcome; launch_error: string | null; freed_estimate: number; leftover_bytes: number;
  backup_path: string | null; backup_failed: { path: string; reason: string }[]; stripped: string[];
}
export interface BackupRow { path: string; ok: boolean; name: string; created_at: string; bytes: number }
export interface RestorePreview {
  name: string; created_at: string; targets: { from: string; to: string }[]; unwritable: string[];
  overwrite_files: number; elevated: boolean; blocked: string | null;
}
export interface RestoreResult { files: number; failures: { path: string; reason: string }[] }
export const uninstallPreview = (key: string) => invoke<UninstallPreview>("uninstall_preview", { key });
// `sources` = the `sig` of every candidate the dialog listed, in id order (path, kind, group members); the backend refuses if any changed.
// `selected` = ids of the rows left checked (empty = uninstall without a backup).
export const runUninstall = (id: number, key: string, sources: string[], selected: number[]) => invoke<UninstallResult>("run_uninstall", { id, key, sources, selected });
export const onUninstallPhase = (cb: (phase: "backup" | "uninstall") => void) =>
  listen<"backup" | "uninstall">("uninstall-phase", (e) => cb(e.payload));
export const stopWaiting = () => invoke<void>("stop_waiting");
export const recheckUninstall = (key: string) => invoke<"gone" | "left" | "unknown">("recheck_uninstall", { key });
export const listBackups = () => invoke<BackupRow[]>("list_backups");
export const restorePreview = (path: string) => invoke<RestorePreview>("restore_preview", { path });
export const runRestore = (path: string) => invoke<RestoreResult>("run_restore", { path });
export const openBackupFolder = (path: string) => invoke<void>("open_backup_folder", { path });

/** [문제 알리기]: the masked report text, and %APPDATA%\disk-god in Explorer. */
export const reportText = () => invoke<string>("report_text");
export const openLogFolder = () => invoke<void>("open_log_folder");

export const tourDone = () => invoke<boolean>("tour_done");
export const setTourDone = (done: boolean) => invoke<void>("set_tour_done", { done });
