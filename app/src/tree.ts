import type { EntryRow } from "./api";

export interface TreeNode {
  name: string;
  path: string;
  isDir: boolean;
  /** Index into ArchiveInfo.entries; folders implied by file paths have none. */
  entry?: number;
  children?: TreeNode[];
  /** Folders: number of entries in the subtree (files and explicit folder entries). */
  total?: number;
}

export interface VisibleRow {
  node: TreeNode;
  depth: number;
}

export interface Tree {
  root: TreeNode;
  /** All folders, including ones only implied by file paths. */
  dirCount: number;
}

/** Build a folder tree from flat entry names. Folders only implied by a file's path are created too. */
export function buildTree(entries: EntryRow[]): Tree {
  const root: TreeNode = { name: "", path: "", isDir: true, children: [] };
  const dirs = new Map<string, TreeNode>([["", root]]);

  const dirFor = (path: string): TreeNode => {
    let node = dirs.get(path);
    if (node) return node;
    const cut = path.lastIndexOf("/");
    const parent = dirFor(cut < 0 ? "" : path.slice(0, cut));
    node = { name: path.slice(cut + 1), path, isDir: true, children: [] };
    parent.children!.push(node);
    dirs.set(path, node);
    return node;
  };

  entries.forEach((e, index) => {
    const path = e[0].replace(/\\/g, "/").replace(/^\/+|\/+$/g, "");
    if (!path) return;
    if (e[5]) {
      dirFor(path).entry = index;
      return;
    }
    const cut = path.lastIndexOf("/");
    dirFor(cut < 0 ? "" : path.slice(0, cut)).children!.push({ name: path.slice(cut + 1), path, isDir: false, entry: index });
  });

  const sort = (n: TreeNode) => {
    n.children!.sort((a, b) => (a.isDir !== b.isDir ? (a.isDir ? -1 : 1) : a.name < b.name ? -1 : a.name > b.name ? 1 : 0));
    n.children!.forEach((c) => c.isDir && sort(c));
  };
  sort(root);
  countTotals(root);
  return { root, dirCount: dirs.size - 1 };
}

/** Rows to show: children of the root, descending only into expanded folders. */
export function visibleRows(root: TreeNode, expanded: Set<string>): VisibleRow[] {
  const out: VisibleRow[] = [];
  const stack: VisibleRow[] = root.children!.map((node) => ({ node, depth: 0 })).reverse();
  while (stack.length) {
    const row = stack.pop()!;
    out.push(row);
    if (row.node.isDir && expanded.has(row.node.path)) {
      for (let i = row.node.children!.length - 1; i >= 0; i--) stack.push({ node: row.node.children![i], depth: row.depth + 1 });
    }
  }
  return out;
}

function countTotals(n: TreeNode): number {
  let total = n.entry !== undefined ? 1 : 0;
  for (const c of n.children!) total += c.isDir ? countTotals(c) : 1;
  n.total = total;
  return total;
}

/** Entry indices in `node`'s subtree, including the node itself. With `keep`, only nodes in it count. */
export function subtreeEntries(node: TreeNode, keep?: Set<TreeNode>): number[] {
  const out: number[] = [];
  const stack = [node];
  while (stack.length) {
    const n = stack.pop()!;
    if (keep && !keep.has(n)) continue;
    if (n.entry !== undefined) out.push(n.entry);
    if (n.children) for (const c of n.children) stack.push(c);
  }
  return out;
}

export interface Filtered {
  rows: VisibleRow[];
  /** Matching nodes plus every folder on the way to one. */
  keep: Set<TreeNode>;
}

/** Rows whose name contains `query` (case-insensitive), with their folders, all expanded. */
export function filterRows(root: TreeNode, query: string): Filtered {
  const q = query.toLowerCase();
  const keep = new Set<TreeNode>();
  const mark = (n: TreeNode): boolean => {
    let hit = n !== root && n.name.toLowerCase().includes(q);
    if (n.children) for (const c of n.children) if (mark(c)) hit = true;
    if (hit) keep.add(n);
    return hit;
  };
  mark(root);
  const rows: VisibleRow[] = [];
  const stack: VisibleRow[] = [];
  const pushKids = (n: TreeNode, depth: number) => {
    for (let i = n.children!.length - 1; i >= 0; i--) if (keep.has(n.children![i])) stack.push({ node: n.children![i], depth });
  };
  pushKids(root, 0);
  while (stack.length) {
    const row = stack.pop()!;
    rows.push(row);
    if (row.node.isDir) pushKids(row.node, row.depth + 1);
  }
  return { rows, keep };
}

/** For every folder: [selected, total] entries in its subtree. With `keep`, only nodes in it count. */
export function selectionCounts(root: TreeNode, selected: Set<number>, keep?: Set<TreeNode>): Map<TreeNode, [number, number]> {
  const counts = new Map<TreeNode, [number, number]>();
  const visit = (n: TreeNode): [number, number] => {
    let sel = 0;
    let total = 0;
    if (n.entry !== undefined && (!keep || keep.has(n))) {
      total++;
      if (selected.has(n.entry)) sel++;
    }
    for (const c of n.children!) {
      if (keep && !keep.has(c)) continue;
      if (c.isDir) {
        const [s, t] = visit(c);
        sel += s;
        total += t;
      } else {
        total++;
        if (selected.has(c.entry!)) sel++;
      }
    }
    counts.set(n, [sel, total]);
    return [sel, total];
  };
  visit(root);
  return counts;
}
