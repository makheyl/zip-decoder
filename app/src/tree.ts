import type { EntryRow } from "./api";

export interface TreeNode {
  name: string;
  path: string;
  isDir: boolean;
  /** Index into ArchiveInfo.entries; folders implied by file paths have none. */
  entry?: number;
  children?: TreeNode[];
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
