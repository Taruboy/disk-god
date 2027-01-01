// @vitest-environment jsdom
import { expect, it } from "vitest";
import { render, screen, fireEvent } from "@testing-library/svelte";
import type { ResultView } from "../lib/api";
import CleanupResult from "./CleanupResult.svelte";

it("detail_list_shows_korean_reasons", async () => {
  const reasons = ["in_use", "denied", "link", "virtual_disk", "other"];
  const result: ResultView = {
    freed: 0, stopped: false, log_error: null, items: [],
    skipped: reasons.map((reason, i) => ({ path: `C:\\c\\${i}`, reason, detail: reason === "virtual_disk" ? "가상 디스크" : "" })),
  };
  render(CleanupResult, { result, scanBusy: false, onrescan: () => {}, ondismiss: () => {} });
  await fireEvent.click(screen.getByRole("button", { name: "자세히" }));
  expect(screen.getAllByRole("listitem").map((li) => li.textContent)).toEqual(
    ["사용 중", "권한 없음", "링크", "가상 디스크", "기타"].map((label, i) => `C:\\c\\${i} — ${label}`),
  );
});
