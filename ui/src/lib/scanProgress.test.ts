import { describe, expect, it } from "vitest";
import { createEta, formatElapsed, formatEta, scanFraction, scanPercent } from "./scanProgress";

describe("scanPercent", () => {
  it("caps at 99 until the scan is done, then 100", () => {
    expect(scanPercent(0, 100, false)).toBe(0);
    expect(scanPercent(50, 100, false)).toBe(12); // bytes come front-loaded: half the bytes ≈ 1/8 of the time
    expect(scanFraction(90, 100)).toBeCloseTo(0.729, 5);
    expect(scanPercent(100, 100, false)).toBe(99);
    expect(scanPercent(130, 100, false)).toBe(99); // hardlinks can run ahead of used space
    expect(scanPercent(80, 100, true)).toBe(100);
  });
  it("a real C: drive walk ends at 95-96% (basis = used minus $MFT), then the post-walk state shows 99", () => {
    expect(scanPercent(98.3, 100, false)).toBe(94);
    expect(scanPercent(98.9, 100, false)).toBe(96);
    expect(scanPercent(98.3, 100, false, true)).toBe(99);
    expect(scanPercent(98.3, null, false, true)).toBeNull();
  });
  it("has no percent without a volume basis (folder scan)", () => {
    expect(scanPercent(50, null, false)).toBeNull();
    expect(scanPercent(50, 0, false)).toBeNull();
  });
});

describe("createEta", () => {
  it("stays hidden before 3 s and before 5%", () => {
    const eta = createEta();
    expect(eta(2_900, 0.5)).toBeNull();
    expect(eta(10_000, 0.049)).toBeNull();
    expect(eta(3_000, 0.05)).not.toBeNull();
  });
  it("starts from elapsed × (1 − p) / p and counts down with a steady rate", () => {
    const eta = createEta();
    expect(eta(5_000, 0.25)).toBeCloseTo(15, 5);
    let last = 15;
    for (let t = 6_000; t <= 15_000; t += 1_000) {
      const r = eta(t, t / 20_000)!; // steady: done at 20 s
      expect(r).toBeLessThanOrEqual(last);
      last = r;
    }
    expect(last).toBeGreaterThanOrEqual(0);
    expect(last).toBeLessThan(10);
  });
  it("does not jump up wildly when the rate drops", () => {
    const eta = createEta();
    eta(5_000, 0.5); // 5 s left
    const r = eta(5_500, 0.1)!; // raw estimate jumps to ~49 s
    expect(r).toBeLessThan(6);
    // but a lasting slowdown is followed, gradually
    let x = r;
    for (let t = 6_000; t <= 60_000; t += 500) x = eta(t, 0.1)!;
    expect(x).toBeGreaterThan(20);
  });
  it("never goes negative", () => {
    const eta = createEta();
    eta(5_000, 0.5);
    expect(eta(6_000, 1)).toBeGreaterThanOrEqual(0);
    expect(eta(60_000, 1)).toBe(0);
  });
});

describe("format", () => {
  it("formatEta rounds to 5 s under a minute, minutes above", () => {
    expect(formatEta(null)).toBe("남은 시간 계산 중…");
    expect(formatEta(0)).toBe("약 5초 남음");
    expect(formatEta(18)).toBe("약 20초 남음");
    expect(formatEta(42)).toBe("약 40초 남음");
    expect(formatEta(58)).toBe("약 1분 남음");
    expect(formatEta(75)).toBe("약 1분 남음");
    expect(formatEta(100)).toBe("약 2분 남음");
  });
  it("formatElapsed", () => {
    expect(formatElapsed(12)).toBe("12초 지남");
    expect(formatElapsed(65)).toBe("1분 5초 지남");
    expect(formatElapsed(120)).toBe("2분 지남");
  });
});
