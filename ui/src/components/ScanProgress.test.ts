// @vitest-environment jsdom
import { describe, expect, it, vi } from "vitest";
import { render, screen } from "@testing-library/svelte";
import ScanProgress from "./ScanProgress.svelte";

const GB = 1024 ** 3;

describe("ScanProgress", () => {
  it("drive scan: percent, determinate bar, files and remaining time", () => {
    vi.useFakeTimers({ now: 100_000 });
    // half of used space found -> 12% of the estimated time
    render(ScanProgress, { root: "C:\\", files: 123456, bytes: 200 * GB, used: 400 * GB, startedAt: 99_000 });
    const bar = screen.getByRole("progressbar");
    expect(bar.getAttribute("aria-valuenow")).toBe("12");
    expect(bar.getAttribute("aria-valuetext")).toBe("12%, 남은 시간 계산 중…");
    expect(screen.getByText("12%")).toBeTruthy();
    expect(document.querySelector(".line")?.textContent?.trim()).toBe("C:\\ 스캔 중 · 파일 123,456개 · 남은 시간 계산 중…");
    expect(screen.getByText("파일을 읽기만 해요. 아무것도 지우거나 바꾸지 않아요.")).toBeTruthy();
    vi.useRealTimers();
  });

  it("after the walk: 99% and 결과 정리 중… instead of a frozen ETA", () => {
    render(ScanProgress, { root: "C:\\", files: 7, bytes: 300 * GB, used: 400 * GB, startedAt: Date.now() - 30_000, finishing: true });
    expect(screen.getByRole("progressbar").getAttribute("aria-valuetext")).toBe("99%, 결과 정리 중…");
    expect(document.querySelector(".line")?.textContent?.trim()).toBe("C:\\ 스캔 중 · 파일 7개 · 결과 정리 중…");
  });

  it("folder scan after the walk: 결과 정리 중…, still no percent", () => {
    render(ScanProgress, { root: "C:\\x", files: 7, bytes: 1, used: null, startedAt: Date.now(), finishing: true });
    expect(screen.getByRole("progressbar").hasAttribute("aria-valuenow")).toBe(false);
    expect(document.querySelector(".line")?.textContent?.trim()).toBe("파일 7개 · 결과 정리 중…");
  });

  it("folder scan: indeterminate bar, files and elapsed time, no percent or ETA", () => {
    vi.useFakeTimers({ now: 100_000 });
    render(ScanProgress, { root: "C:\\Users\\me", files: 4321, bytes: 9 * GB, used: null, startedAt: 88_000 });
    const bar = screen.getByRole("progressbar");
    expect(bar.hasAttribute("aria-valuenow")).toBe(false);
    expect(screen.getByText(/파일 4,321개 확인 중… · 12초 지남/)).toBeTruthy();
    expect(document.body.textContent).not.toMatch(/%|남음/);
    vi.useRealTimers();
  });
});
