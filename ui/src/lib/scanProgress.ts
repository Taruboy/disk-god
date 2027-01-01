// Scan progress: percent of volume used space, a smoothed remaining-time estimate, and its Korean wording.

/**
 * Estimated fraction of scan time done, from bytes found ÷ volume used space. Bytes arrive front-loaded (big
 * files sit near the top: ~45% of bytes in the first 10% of the time on C:\), so the byte share is cubed, which
 * tracks elapsed time within ~4% on average over two measured C:\ scans.
 * ponytail: exponent calibrated on one PC (cold 43 s and warm 24 s scans); refit if other disks drift.
 */
export function scanFraction(bytes: number, used: number): number {
  return Math.min(1, bytes / used) ** 3;
}

/**
 * Whole percent of scanFraction; 99 at most until `done`. null without a basis (folder scan).
 * `finishing` (the walk is over, results are being put together) shows 99: a real C: walk ends at 95-96%
 * because space the walk cannot see (System Volume Information without admin, etc.) is unknown up front.
 */
export function scanPercent(bytes: number, used: number | null, done: boolean, finishing = false): number | null {
  if (!used) return null;
  if (done) return 100;
  if (finishing) return 99;
  return Math.min(99, Math.floor(scanFraction(bytes, used) * 100));
}

/**
 * Returns an estimator fed (elapsed ms, fraction 0..1) that answers remaining seconds, or null while too early
 * (< 3 s or < 5%). The raw estimate elapsed × (1 − p) / p is smoothed: between updates the last estimate
 * counts down with the clock, moves toward the raw value with a ~2 s time constant, and rises by at most
 * the time that passed, so a slow folder shows up gradually instead of as a jump.
 */
export function createEta() {
  let prev: number | null = null;
  let prevT = 0;
  return (elapsedMs: number, p: number): number | null => {
    if (elapsedMs < 3000 || p < 0.05) return null;
    const t = elapsedMs / 1000;
    const raw = (t * (1 - Math.min(p, 1))) / p;
    if (prev === null) {
      prev = raw;
    } else {
      const dt = Math.max(0, t - prevT);
      const aged = Math.max(0, prev - dt);
      const target = aged + (1 - Math.exp(-dt / 2)) * (raw - aged);
      prev = Math.max(0, Math.min(target, prev + dt));
    }
    prevT = t;
    return prev;
  };
}

export const FINISHING = "결과 정리 중…";

export function formatEta(sec: number | null): string {
  if (sec === null) return "남은 시간 계산 중…";
  const five = Math.max(5, Math.round(sec / 5) * 5);
  return five < 60 ? `약 ${five}초 남음` : `약 ${Math.max(1, Math.round(sec / 60))}분 남음`;
}

export function formatElapsed(sec: number): string {
  const s = Math.floor(sec);
  const m = Math.floor(s / 60);
  if (!m) return `${s}초 지남`;
  return s % 60 ? `${m}분 ${s % 60}초 지남` : `${m}분 지남`;
}
