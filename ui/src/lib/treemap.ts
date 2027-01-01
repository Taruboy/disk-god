import { hierarchy, treemap, treemapSquarify } from "d3-hierarchy";
import type { NodeView } from "./api";

export type Tile = { id: number | null; name: string; x0: number; y0: number; x1: number; y1: number; bytes: number; kind: string; system: boolean; others?: number };

type Leaf = { id: number | null; name: string; bytes: number; kind: string; system: boolean; others?: number; children?: Leaf[] };

const KEEP = 150;

// Sizes use `allocated`. The virtual $MFT row and 0-byte items are excluded. The top KEEP items
// always get their own tile; of the rest, those under minShare of the total fold into one
// "기타 N개" tile (a lone one stays as itself).
export function layout(items: NodeView[], width: number, height: number, minShare = 0.005): Tile[] {
  const real = items.filter((n) => !n.virtual_row && n.allocated > 0).sort((a, b) => b.allocated - a.allocated);
  const total = real.reduce((s, n) => s + n.allocated, 0);
  if (total <= 0 || !(width > 0) || !(height > 0)) return [];
  const folded = real.filter((n, i) => i >= KEEP && n.allocated < total * minShare);
  const fold = folded.length > 1 ? new Set(folded) : new Set<NodeView>();
  const big: Leaf[] = real.filter((n) => !fold.has(n))
    .map((n) => ({ id: n.id, name: n.name, bytes: n.allocated, kind: n.kind, system: !!n.system }));
  if (fold.size) big.push({ id: null, name: `기타 ${fold.size}개`, bytes: folded.reduce((s, n) => s + n.allocated, 0), kind: "others", system: false, others: fold.size });
  const root = hierarchy<Leaf>({ id: null, name: "", bytes: 0, kind: "", system: false, children: big })
    .sum((d) => (d.children ? 0 : d.bytes))
    .sort((a, b) => (b.value ?? 0) - (a.value ?? 0));
  treemap<Leaf>().tile(treemapSquarify).size([width, height]).round(false)(root);
  return (root.leaves() as unknown as { x0: number; y0: number; x1: number; y1: number; data: Leaf }[]).map((l) => ({
    id: l.data.id, name: l.data.name, x0: l.x0, y0: l.y0, x1: l.x1, y1: l.y1,
    bytes: l.data.bytes, kind: l.data.kind, system: l.data.system, others: l.data.others,
  }));
}
