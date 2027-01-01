import { describe, expect, it } from "vitest";
import { formatBytes, localDate, percent, period, usageBar } from "./format";

describe("format", () => {
  it("formatBytes", () => {
    expect(formatBytes(0)).toBe("0 B");
    expect(formatBytes(1536)).toBe("1.50 KB");
    expect(formatBytes(5 * 1024 ** 3)).toBe("5.00 GB");
  });
  it("percent", () => {
    expect(percent(1, 0)).toBe("0%");
    expect(percent(25, 100)).toBe("25%");
  });
});

describe("usageBar", () => {
  it("splits the used space into what stays and what can be reclaimed", () => {
    expect(usageBar(300, 400, 100)).toEqual({ rest: 50, reclaim: 25 });
  });
  it("never runs past the end: reclaim over used, used over total, no total", () => {
    expect(usageBar(300, 400, 900)).toEqual({ rest: 0, reclaim: 75 });
    expect(usageBar(500, 400, 100)).toEqual({ rest: 75, reclaim: 25 });
    expect(usageBar(0, 0, 0)).toEqual({ rest: 0, reclaim: 0 });
  });
});

describe("localDate / period", () => {
  it("localDate is local YYYY-MM-DD", () => {
    const d = new Date(2026, 10, 12, 0, 30);
    expect(localDate(d.getTime() / 1000)).toBe("2026-11-12");
  });
  it("period boundaries", () => {
    expect(period(29)).toBe("29일");
    expect(period(30)).toBe("1개월");
    expect(period(364)).toBe("12개월");
    expect(period(365)).toBe("1년");
    expect(period(395)).toBe("1년 1개월");
  });
});
