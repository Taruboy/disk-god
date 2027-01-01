// Drill state shared by the list view (and the Task 5 treemap): `nav.stack`, `drillTo`, `goTo`.
import { listChildren, type Crumb, type NodeView } from "./api";

export const nav = $state<{ stack: Crumb[]; items: NodeView[] }>({ stack: [], items: [] });

// Stack changes only after list_children succeeds; errors propagate to the caller.
async function show(stack: Crumb[]) {
  nav.items = await listChildren(stack[stack.length - 1].id);
  nav.stack = stack;
}
// Jump to a path from ancestors_of; a target without children (a file) opens its parent instead.
export async function openPath(crumbs: Crumb[]) {
  const items = await listChildren(crumbs[crumbs.length - 1].id);
  if (items.length || crumbs.length < 2) { nav.items = items; nav.stack = crumbs; }
  else await show(crumbs.slice(0, -1));
}
export const resetTo = (root: Crumb) => show([root]);
export const drillTo = (n: Crumb) => show([...nav.stack, { id: n.id, name: n.name, allocated: n.allocated }]);
export const goTo = (i: number) => show(nav.stack.slice(0, i + 1));
export function clear() {
  nav.stack = [];
  nav.items = [];
}
