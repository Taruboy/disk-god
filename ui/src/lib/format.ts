export function formatBytes(n: number): string {
  for (const [s, d] of [["GB", 1024 ** 3], ["MB", 1024 ** 2], ["KB", 1024]] as const)
    if (n >= d) return (n / d).toFixed(2) + " " + s;
  return n + " B";
}

export function percent(part: number, whole: number): string {
  return whole > 0 ? Math.round((part / whole) * 100) + "%" : "0%";
}

export function localDate(sec: number): string {
  const d = new Date(sec * 1000);
  const p = (n: number) => String(n).padStart(2, "0");
  return `${d.getFullYear()}-${p(d.getMonth() + 1)}-${p(d.getDate())}`;
}

export function period(days: number): string {
  if (days < 30) return `${days}일`;
  if (days < 365) return `${Math.floor(days / 30)}개월`;
  const y = Math.floor(days / 365), m = Math.floor((days % 365) / 30);
  return m === 0 ? `${y}년` : `${y}년 ${m}개월`;
}

/** The used part of the disk, in percent of the whole, split into what stays and what can be reclaimed. */
export function usageBar(used: number, total: number, reclaim: number): { rest: number; reclaim: number } {
  if (total <= 0) return { rest: 0, reclaim: 0 };
  const u = Math.min(used, total), r = Math.min(reclaim, u);
  return { rest: ((u - r) / total) * 100, reclaim: (r / total) * 100 };
}
