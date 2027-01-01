// Dev-only fake backend so the UI runs in a plain browser (`npm --prefix ui run dev`).
// api.ts loads this only when import.meta.env.DEV and not inside Tauri; it never reaches the release bundle.
// Nothing here touches the disk: cleanup/uninstall/restore just resolve with fake results.
// URL: ?mock=drive (default, whole C:\) | folder (a folder scan) | empty (pre-scan screen); &tab=owners|folders|suggest|backups; &backups=0 (no backups, for the empty state); &view=treemap; &tour=0 (skip the first-scan tour; it shows once per page load otherwise); &scan=0 (skip the fake scan, results at once); &scanhold=1 (the scan stops at ~45% and never finishes, for screenshots of the progress screen)
import type { BackupRow, Crumb, LocationRow, NodeView, OwnerRow, SuggestionRow, UnclassifiedView } from "./api";

export const MOCK_MARKER = "__disk_god_dev_mock__";
const q = new URLSearchParams(location.search);
const mode = q.get("mock") ?? "drive";
const GB = 1024 ** 3, MB = 1024 ** 2;
const day = 86400, now = Math.floor(Date.now() / 1000);
const wait = (ms: number) => new Promise((r) => setTimeout(r, ms));

const node = (id: number, name: string, allocated: number, o: Partial<NodeView> = {}): NodeView => ({
  id, name, is_dir: true, logical: Math.round(allocated * 0.97), allocated, has_children: true, kind: "dir", system: null, virtual_row: false, ...o,
});
// id -> [crumb name, children]
const tree: Record<number, NodeView[]> = {
  1: [
    node(2, "Program Files (x86)", 182 * GB), node(3, "Users", 141 * GB), node(4, "Windows", 38 * GB),
    node(5, "Program Files", 27 * GB),
    node(6, "pagefile.sys", 16 * GB, { is_dir: false, has_children: false, kind: "file", system: { label: "가상 메모리", note: "Windows가 메모리 대신 쓰는 파일입니다" } }),
    node(7, "hiberfil.sys", 6.4 * GB, { is_dir: false, has_children: false, kind: "file", system: { label: "최대 절전", note: "최대 절전 모드용 파일입니다" } }),
    node(8, "System Volume Information", 0, { has_children: false, kind: "denied", system: { label: "복원 지점", note: "시스템 복원 지점이 들어 있습니다" } }),
    node(9, "Documents and Settings", 0, { has_children: false, kind: "link" }),
    node(10, "$MFT", 1.1 * GB, { is_dir: false, has_children: false, kind: "file", virtual_row: true }),
  ],
  2: [node(20, "Steam", 168 * GB), node(21, "Microsoft", 9 * GB), node(22, "Common Files", 5 * GB)],
  3: [node(30, "minsu", 139 * GB), node(31, "Public", 2 * GB)],
  20: [node(200, "steamapps", 166 * GB), node(201, "logs", 410 * MB, { has_children: false })],
  30: [node(300, "AppData", 64 * GB), node(301, "Documents", 31 * GB), node(302, "Downloads", 24 * GB), node(303, "dev", 20 * GB)],
};
const names: Record<number, string> = { 1: "C:\\", 2: "Program Files (x86)", 3: "Users", 20: "Steam", 30: "minsu", 200: "steamapps", 303: "dev" };

const owners: OwnerRow[] = [
  { id: 1, kind: "game", name: "Elden Ring", evidence: "Steam 라이브러리", bytes: 61 * GB, removable: 1.2 * GB, user_data: 0.3 * GB, last_used: now - 12 * day, last_source: "Steam", playtime_min: 9120, shared_name: false },
  { id: 2, kind: "game", name: "Cyberpunk 2077", evidence: "Steam 라이브러리", bytes: 72 * GB, removable: 0.4 * GB, user_data: 1.1 * GB, last_used: now - 410 * day, last_source: "Steam", playtime_min: 3300, shared_name: false },
  { id: 3, kind: "game", name: "Hollow Knight", evidence: "Steam 라이브러리", bytes: 9 * GB, removable: 0, user_data: 0.01 * GB, last_used: null, last_source: null, playtime_min: null, shared_name: false },
  { id: 4, kind: "program", name: "Adobe Photoshop 2025", evidence: "설치된 프로그램 목록", bytes: 7.8 * GB, removable: 2.1 * GB, user_data: 0.2 * GB, last_used: now - 3 * day, last_source: "시작 메뉴", playtime_min: null, shared_name: false },
  { id: 5, kind: "program", name: "Visual Studio Code", evidence: "설치된 프로그램 목록", bytes: 1.4 * GB, removable: 0.6 * GB, user_data: 0.1 * GB, last_used: now - day, last_source: "게임 바", playtime_min: null, shared_name: false },
  { id: 6, kind: "devcache", name: "npm 캐시", evidence: "알려진 개발 도구 폴더", bytes: 6.2 * GB, removable: 0, user_data: 0, last_used: null, last_source: null, playtime_min: null, shared_name: false },
  { id: 7, kind: "devcache", name: "Cargo 레지스트리", evidence: "알려진 개발 도구 폴더", bytes: 4.9 * GB, removable: 0, user_data: 0, last_used: null, last_source: null, playtime_min: null, shared_name: false },
  { id: 8, kind: "system", name: "Windows", evidence: "시스템 폴더", bytes: 38 * GB, removable: 0, user_data: 0, last_used: null, last_source: null, playtime_min: null, shared_name: false },
  { id: 9, kind: "userfiles", name: "문서·다운로드", evidence: "사용자 폴더", bytes: 55 * GB, removable: 0, user_data: 0, last_used: null, last_source: null, playtime_min: null, shared_name: false },
  { id: 10, kind: "unlinked", name: "OldLauncher", evidence: "AppData 폴더 이름", bytes: 3.3 * GB, removable: 0, user_data: 0, last_used: null, last_source: null, playtime_min: null, shared_name: false },
  { id: 11, kind: "game", name: "Riders Republic", evidence: "Ubisoft Connect", bytes: 28 * GB, removable: 0, user_data: 0.2 * GB, last_used: null, last_source: null, playtime_min: null, shared_name: false },
  { id: 12, kind: "program", name: "Creative Suite Tools", evidence: "설치된 프로그램 목록", bytes: 1.6 * GB, removable: 0, user_data: 0, last_used: null, last_source: null, playtime_min: null, shared_name: false },
];
const loc = (node_id: number, path: string, bytes: number, o: Partial<LocationRow> = {}): LocationRow => ({
  node_id, path, bytes, removable: 0, user_data: 0, virtual_disk: 0, removable_reasons: [], in_install_dir: true, evidence: "", ...o,
});
const details: Record<number, LocationRow[]> = {
  1: [
    loc(200, "C:\\Program Files (x86)\\Steam\\steamapps\\common\\ELDEN RING", 59.5 * GB, { removable: 1.2 * GB, removable_reasons: [["캐시", 0.9 * GB], ["로그", 0.3 * GB]] }),
    loc(300, "C:\\Users\\minsu\\AppData\\Roaming\\EldenRing", 0.3 * GB, { user_data: 0.3 * GB, in_install_dir: false }),
  ],
  10: [loc(300, "C:\\Users\\minsu\\AppData\\Local\\OldLauncher", 3.3 * GB, { virtual_disk: 2 * GB, removable_reasons: [["캐시", 0.8 * GB]], in_install_dir: false })],
};

// adds up to the summary's unclassified: 4.1 GB
const unclassified: UnclassifiedView = {
  items: [
    { node_id: 302, path: "C:\\Users\\minsu\\Downloads\\old-iso", loose_files: false, bytes: 2.2 * GB, files: 14, modified: now - 220 * day },
    { node_id: 303, path: "C:\\Users\\minsu\\dev\\datasets", loose_files: false, bytes: 1.1 * GB, files: 3820, modified: now - 40 * day },
    { node_id: 30, path: "C:\\Users\\minsu", loose_files: true, bytes: 0.5 * GB, files: 37, modified: null },
  ],
  rest_count: 112, rest_bytes: 0.3 * GB,
};
const sug = (o: Partial<SuggestionRow> & Pick<SuggestionRow, "key" | "name" | "bytes" | "group">): SuggestionRow => ({
  counted: true, recent: false, node_id: 300, owner_id: null, last_used_unix: null, reasons: [], tool: null, project: false, idle_days: null,
  lose: null, how: null, days: null, source: null, start_menu_only: false, playtime_min: null, relaunch: null, never: false,
  share: null, deletable: true, blocked: null, ...o,
});
const suggestions: SuggestionRow[] = [
  sug({ key: "removable:temp", name: "Windows 임시 파일", bytes: 4.2 * GB, group: "removable", reasons: [["임시 파일", 4.2 * GB]] }),
  sug({ key: "removable:ps-cache", name: "Adobe Photoshop 2025 캐시", bytes: 2.1 * GB, group: "removable", reasons: [["캐시", 2.1 * GB]], owner_id: 4 }),
  sug({ key: "removable:dumps", name: "크래시 덤프", bytes: 64 * MB, group: "removable", reasons: [["크래시 덤프", 64 * MB]] }),
  sug({ key: "removable:edge", name: "Microsoft Edge 캐시", bytes: 1.3 * GB, group: "removable", reasons: [["캐시", 1.3 * GB]], deletable: false, blocked: "실행 중이라 지금은 지울 수 없습니다" }),
  sug({ key: "rebuildable:npm", name: "npm 캐시", bytes: 6.2 * GB, group: "rebuildable", tool: "npm", idle_days: 48 }),
  sug({ key: "rebuildable:nm", name: "dev\\shop-app\\node_modules", bytes: 1.8 * GB, group: "rebuildable", tool: "npm", project: true, idle_days: 5, recent: true }),
  sug({ key: "setting:hiber", name: "최대 절전 파일 (hiberfil.sys)", bytes: 6.4 * GB, group: "setting", lose: "최대 절전 모드를 못 씁니다", how: "관리자 명령 프롬프트에서 powercfg /h off" }),
  sug({ key: "setting:restore", name: "시스템 복원 지점", bytes: 8 * GB, group: "setting", counted: false, lose: "이전 복원 지점이 사라집니다", how: "시스템 보호 설정에서 사용량 줄이기" }),
  sug({ key: "stale:cp2077", name: "Cyberpunk 2077", bytes: 72 * GB, group: "stale", owner_id: 2, days: 410, source: "Steam", playtime_min: 3300, relaunch: "Steam", counted: false }),
  sug({ key: "stale:hk", name: "Hollow Knight", bytes: 9 * GB, group: "stale", owner_id: 3, never: true, relaunch: "Steam", counted: false }),
  sug({ key: "unknown:old", name: "OldLauncher", bytes: 3.3 * GB, group: "unknown", owner_id: 10, counted: false }),
  sug({ key: "unknown:riders", name: "Riders Republic", bytes: 28 * GB, group: "unknown", owner_id: 11, counted: false }),
  sug({ key: "unknown:tools", name: "Creative Suite Tools", bytes: 1.6 * GB, group: "unknown", owner_id: 12, counted: false }),
  sug({ key: "notice:elden", name: "Elden Ring", bytes: 61 * GB, group: "notice", owner_id: 1, share: 0.13, days: 12, source: "Steam", counted: false }),
  sug({ key: "other:vscode", name: "Visual Studio Code", bytes: 1.4 * GB, group: "other", owner_id: 5, last_used_unix: now - day, source: "게임 바", counted: false }),
];
const backups: BackupRow[] = q.get("backups") === "0" ? [] : [
  { path: "C:\\Users\\minsu\\disk-god-backups\\Cyberpunk 2077 2026-11-02", ok: true, name: "Cyberpunk 2077", created_at: "2026-11-02 21:14", bytes: 220 * MB },
  { path: "C:\\Users\\minsu\\disk-god-backups\\broken", ok: false, name: "Witcher 3", created_at: "2026-09-18 10:02", bytes: 0 },
];

const summary = (root: string) => {
  const vol = mode !== "folder";
  return {
    root_id: vol ? 1 : 30, root_path: vol ? root : "C:\\Users\\minsu", total: 476 * GB, used: 412 * GB, scanned: vol ? 389 * GB : 139 * GB,
    unscannable: vol ? 0 : 0.4 * GB, skipped_count: 7, finished_at: new Date().toISOString(), mft: 1.1 * GB, unexplained: vol ? 21.9 * GB : 0,
    is_volume_root: vol, elevated: false, unclassified: 4.1 * GB, unlinked: 3.3 * GB, inventory_warnings: 0,
  };
};

let tourDone = q.get("tour") === "0"; // in-memory only: reload shows the tour again
const handlers: Record<string, (a: any) => unknown> = {
  take_startup_scan: () => (mode === "empty" ? null : "C:\\"),
  start_scan: async ({ root }) => { await fakeProgress(); return summary(root); },
  list_children: ({ id }) => tree[id] ?? [],
  ancestors_of: ({ nodeId }): Crumb[] => [{ id: 1, name: "C:\\", allocated: 389 * GB }, { id: 3, name: "Users", allocated: 141 * GB }, { id: 30, name: names[30], allocated: 139 * GB }, ...(nodeId === 303 ? [{ id: 303, name: "dev", allocated: 20 * GB }] : [])],
  relaunch_elevated: () => undefined,
  list_owners: () => owners,
  list_unclassified: () => unclassified,
  owner_detail: ({ id }) => details[id] ?? [loc(300, `C:\\Users\\minsu\\AppData\\Local\\${owners.find((o) => o.id === id)?.name ?? MOCK_MARKER}`, owners.find((o) => o.id === id)?.bytes ?? 0)],
  owner_usage: ({ id }) => (id === 1 ? [{ source: "Steam", when: now - 12 * day, why: "마지막 플레이" }] : []),
  list_suggestions: () => suggestions,
  dismissed_keys: () => [],
  set_dismissed: () => undefined,
  tour_done: () => tourDone,
  set_tour_done: ({ done }: { done: boolean }) => { tourDone = done; },
  plan_cleanup: ({ keys }: { keys: string[] }) => {
    const items = suggestions.filter((s) => keys.includes(s.key)).map((s) => ({
      key: s.key, name: s.name, group: s.group, expected_bytes: s.bytes, files: 1834, dirs: 112, recent_days: s.project ? s.idle_days : null, onedrive: false, rejected: 0,
    }));
    return { id: 1, items, expected_bytes: items.reduce((t, i) => t + i.expected_bytes, 0), rejected: [{ path: "C:\\Windows\\Temp\\locked.tmp", item_key: keys[0], reason: "사용 중" }] };
  },
  run_cleanup: async () => { await wait(500); return { freed: 3.9 * GB, stopped: false, log_error: null, items: [], skipped: [] }; },
  cancel_cleanup: () => undefined,
  cleaned_items: () => ({}),
  uninstall_preview: ({ key }) => ({
    id: 1, name: suggestions.find((s) => s.key.endsWith(key))?.name ?? key, bytes: 72 * GB, method: "steam", method_label: "Steam 제거",
    backup: {
      dest: "C:\\Users\\minsu\\disk-god-backups", home: "C:\\Users\\minsu",
      candidates: [
        { id: 0, sig: "a", path: "C:\\Users\\minsu\\AppData\\Local\\CD Projekt Red\\Cyberpunk 2077", kind: "dir", count: null, bytes: 180 * MB, checked: true, reason: null },
        { id: 1, sig: "b", path: "C:\\Users\\minsu\\Saved Games\\CD Projekt Red", kind: "dir", count: null, bytes: 40 * MB, checked: true, reason: null },
        { id: 2, sig: "c", path: "C:\\Users\\minsu\\AppData\\Local\\CD Projekt Red", kind: "group", count: 12, bytes: 2 * MB, checked: false, reason: "설치 폴더 안이라 뺐습니다" },
      ],
      excluded: [{ name: "셰이더 캐시", bytes: 1.4 * GB }],
    },
    download_bytes: 70 * GB, elevated: false, blocked: null,
  }),
  run_uninstall: async ({ selected }: { selected?: unknown[] }) => { await wait(500); return { outcome: "launched", launch_error: null, freed_estimate: 0, leftover_bytes: 0, backup_path: selected?.length ? "C:\Users\minsu\disk-god-backups\Cyberpunk 2077 2026-12-13" : null, backup_failed: [], stripped: [] }; },
  stop_waiting: () => undefined,
  recheck_uninstall: () => "gone",
  list_backups: () => backups,
  restore_preview: ({ path }) => ({
    name: backups.find((b) => b.path === path)?.name ?? "", created_at: "2026-11-02 21:14",
    targets: [{ from: "a", to: "C:\\Users\\minsu\\AppData\\Local\\CD Projekt Red\\Cyberpunk 2077" }], unwritable: [], overwrite_files: 3, elevated: false, blocked: null,
  }),
  run_restore: async () => { await wait(300); return { files: 42, failures: [] }; },
  open_backup_folder: () => undefined,
  report_text: () => [
    "disk-god 0.7.0 · Windows 빌드 26300 · 관리자 아니오",
    "스캔 대상 C:\\ · 2026-12-16T00:00:00Z",
    "", "[요약]", "사용 412.30 GB", "되찾을 수 있음 38.20 GB", "원인 불명 2.10 GB", "분류 안 됨 9.80 GB", "연결 안 됨 1.20 GB",
    "", "[주인별]", "game 6개 210.40 GB", "program 41개 88.10 GB", "devcache 3개 25.80 GB",
    "", "[정리 제안]", "removable 9개 12.40 GB", "rebuildable 4개 25.80 GB",
    "", "[분류 안 됨 상위 10]", "%USERPROFILE%\\Downloads\\iso 4.20 GB", "D:\\<user>\\old 1.10 GB",
    "", "[최근 오류]", "2026-12-16T09:05:01 [error] owner_detail: 잘못된 소유자 ID입니다", "",
  ].join("\n"),
  open_log_folder: () => undefined,
};

export async function invoke<T>(cmd: string, args: Record<string, unknown> = {}): Promise<T> {
  const h = handlers[cmd];
  if (!h) throw new Error(`devMock: no handler for ${cmd}`);
  return (await h(args)) as T;
}
const listeners: Record<string, Set<(e: { payload: any }) => void>> = {};
export const listen = async (event: string, cb: (e: { payload: any }) => void) => {
  (listeners[event] ??= new Set()).add(cb);
  return () => listeners[event].delete(cb);
};

// Emits scan-progress every 100 ms with bytes ∝ time^(1/3) (front-loaded, like a real C:\ walk) for ~4 s;
// then the post-walk (finishing) state for 0.6 s; with &scanhold=1 it runs a 30 s scan and freezes at 45% so the screen can be captured.
async function fakeProgress() {
  const hold = q.get("scanhold") === "1";
  if (q.get("scan") === "0") return; // &scan=0: results at once, for screenshot tools that capture on network idle
  const dur = hold ? 30_000 : 4_000, used = mode === "folder" ? null : 412 * GB, t0 = Date.now();
  for (;;) {
    const f = Math.min(1, (Date.now() - t0) / dur);
    const payload = { files: Math.round(f * 1_502_208), bytes: Math.round(f ** (1 / 3) * 0.985 * 412 * GB), used, finishing: false };
    for (const cb of listeners["scan-progress"] ?? []) cb({ payload });
    if (f >= 1) {
      for (const cb of listeners["scan-progress"] ?? []) cb({ payload: { ...payload, finishing: true } });
      return wait(600); // post-walk: inventory, attribution, usage
    }
    if (hold && f >= 0.45) return new Promise<never>(() => {});
    await wait(100);
  }
}
