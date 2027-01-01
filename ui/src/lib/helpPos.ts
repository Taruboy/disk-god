// Where the "?" box goes: under the trigger, kept 8px inside the window, flipped above if it would run off the bottom.
// If it fits on neither side it goes on the roomier side and `maxH` caps it to that room (the box then scrolls).
export interface Rect { left: number; right: number; top: number; bottom: number }
const MARGIN = 8, GAP = 4;
export function placeBox(t: Rect, box: { w: number; h: number }, vp: { w: number; h: number }) {
  const left = Math.max(MARGIN, Math.min(t.left, vp.w - box.w - MARGIN));
  const below = vp.h - MARGIN - (t.bottom + GAP), above = t.top - GAP - MARGIN;
  if (box.h <= below) return { left, top: t.bottom + GAP };
  if (box.h <= above) return { left, top: t.top - GAP - box.h };
  const room = Math.max(below, above, 0);
  return { left, top: below >= above ? t.bottom + GAP : t.top - GAP - room, maxH: room };
}
