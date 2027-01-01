import { describe, expect, it } from "vitest";
import { layout } from "./treemap";
import type { NodeView } from "./api";

const n = (id: number, allocated: number, extra: Partial<NodeView> = {}): NodeView => ({
  id, name: "n" + id, is_dir: false, logical: allocated, allocated, has_children: false,
  kind: "file", system: null, virtual_row: false, ...extra,
});

describe("treemap layout", () => {
  it("handles empty and zero", () => {
    expect(layout([], 100, 100)).toEqual([]);
    expect(layout([n(1, 0), n(2, 0)], 100, 100)).toEqual([]);
    const t = layout([n(1, 5), n(2, 0)], 100, 100);
    expect(t.every((x) => [x.x0, x.y0, x.x1, x.y1].every(Number.isFinite))).toBe(true);
  });
  it("tiles cover area", () => {
    const t = layout([n(1, 50), n(2, 30), n(3, 20)], 100, 100);
    expect(t).toHaveLength(3);
    const area = t.reduce((s, x) => s + (x.x1 - x.x0) * (x.y1 - x.y0), 0);
    expect(Math.abs(area - 10000) / 10000).toBeLessThan(0.01);
  });
  it("small items grouped", () => {
    const big = Array.from({ length: 150 }, (_, i) => n(i + 1, 100000));
    const t = layout([...big, ...[1001, 1002, 1003, 1004, 1005].map((i) => n(i, 100))], 100, 100);
    expect(t).toHaveLength(151);
    expect(t.filter((x) => x.id === null && x.others === 5)).toHaveLength(1);
  });
  it("keeps top 150 and folds the uniform rest", () => {
    const t = layout(Array.from({ length: 300 }, (_, i) => n(i + 1, 100)), 1000, 1000);
    expect(t).toHaveLength(151);
    expect(t.filter((x) => x.id !== null)).toHaveLength(150);
    expect(t.find((x) => x.id === null)?.name).toBe("기타 150개");
    const area = t.reduce((s, x) => s + (x.x1 - x.x0) * (x.y1 - x.y0), 0);
    expect(Math.abs(area - 1e6) / 1e6).toBeLessThan(0.01);
  });
  it("a single small item is not folded", () => {
    const items = [...Array.from({ length: 150 }, (_, i) => n(i + 1, 1000)), n(999, 1)];
    const t = layout(items, 100, 100);
    expect(t).toHaveLength(151);
    expect(t.some((x) => x.id === null)).toBe(false);
    expect(t.some((x) => x.id === 999)).toBe(true);
  });
  it("excludes virtual row", () => {
    expect(layout([n(1, 10), n(4294967295, 999, { virtual_row: true })], 100, 100)).toHaveLength(1);
  });
});
