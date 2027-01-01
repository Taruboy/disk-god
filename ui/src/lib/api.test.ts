import { beforeEach, describe, expect, it, vi } from "vitest";

const tauriInvoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke: tauriInvoke }));
import { startScan } from "./api";

const logCalls = () => tauriInvoke.mock.calls.filter(([c]) => c === "log_ui_error");

describe("shared invoke", () => {
  beforeEach(() => { tauriInvoke.mockReset(); });

  it("invoke_failure_is_logged_and_rethrown", async () => {
    const boom = new Error("boom");
    tauriInvoke.mockImplementation(async (cmd: string) => { if (cmd === "start_scan") throw boom; });
    await expect(startScan("C")).rejects.toBe(boom);
    expect(logCalls()).toEqual([["log_ui_error", { cmd: "start_scan", msg: "Error: boom" }]]);

    // the log call failing too: the caller still gets the original error, nothing else escapes
    tauriInvoke.mockReset();
    tauriInvoke.mockImplementation(async (cmd: string) => { throw cmd === "start_scan" ? "scan failed" : new Error("log failed"); });
    await expect(startScan("C")).rejects.toBe("scan failed");
    expect(logCalls()).toEqual([["log_ui_error", { cmd: "start_scan", msg: "scan failed" }]]);
  });

  it("success_is_not_logged", async () => {
    tauriInvoke.mockResolvedValue({ root_id: 1 });
    await expect(startScan("C")).resolves.toEqual({ root_id: 1 });
    expect(logCalls()).toHaveLength(0);
  });
});
