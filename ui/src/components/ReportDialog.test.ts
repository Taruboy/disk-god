// @vitest-environment jsdom
import { describe, expect, it, vi } from "vitest";
import { render, screen, fireEvent, waitFor } from "@testing-library/svelte";
import ReportDialog from "./ReportDialog.svelte";

const text = "disk-god 0.7.0 · Windows 빌드 26300\n\n[최근 오류]\n(없음)\n";
const clip = (writeText: () => Promise<void>) => Object.defineProperty(navigator, "clipboard", { value: { writeText: vi.fn(writeText) }, configurable: true });

function open() {
  const opener = document.body.appendChild(document.createElement("button"));
  opener.focus();
  const r = render(ReportDialog, { text, onclose: () => r.unmount() });
  return opener;
}

describe("ReportDialog", () => {
  it("report_dialog_copy_and_close", async () => {
    clip(async () => {});
    const opener = open();
    const copy = screen.getByRole("button", { name: "복사" });
    expect(document.activeElement).toBe(copy);
    expect((screen.getByRole("textbox") as HTMLTextAreaElement).value).toBe(text);
    expect(screen.getByText("이 내용은 인터넷으로 보내지 않아요. 복사해서 직접 보내 주세요.")).toBeTruthy();
    expect(screen.getByText("폴더 이름이 들어 있어요. 보내기 전에 확인하세요.")).toBeTruthy();
    expect(screen.getByText("보낼 때는 [복사]한 내용이나 disk-god.log만 보내 주세요. actions.log에는 전체 경로가 있어요.")).toBeTruthy();
    await fireEvent.click(copy);
    expect(navigator.clipboard.writeText).toHaveBeenCalledWith(text);
    await fireEvent.keyDown(window, { key: "Escape" });
    expect(screen.queryByRole("dialog")).toBeNull();
    await waitFor(() => expect(document.activeElement).toBe(opener));
    opener.remove();
  });

  it("report_dialog_copy_failure_selects_text", async () => {
    clip(async () => { throw new Error("denied"); });
    const opener = open();
    await fireEvent.click(screen.getByRole("button", { name: "복사" }));
    expect(await screen.findByText("직접 선택해서 복사해 주세요")).toBeTruthy();
    const box = screen.getByRole("textbox") as HTMLTextAreaElement;
    expect(document.activeElement).toBe(box);
    expect([box.selectionStart, box.selectionEnd]).toEqual([0, text.length]);
    await fireEvent.click(screen.getByRole("button", { name: "닫기" }));
    expect(screen.queryByRole("dialog")).toBeNull();
    opener.remove();
  });
});
