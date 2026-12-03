// Run: node --test tests/  (Node 23+ strips TypeScript types natively)
import { test } from "node:test";
import assert from "node:assert/strict";
import { buildTree, visibleRows } from "../src/tree.ts";

const row = (name: string, isDir = false) => [name, 1, 1, "Stored", false, isDir, null] as never;

test("implied folders, sorting, explicit dir entries and odd separators", () => {
  const { root, dirCount } = buildTree([row("b.txt"), row("z/y/x.txt"), row("a/", true), row("a/k.txt"), row("win\\path.txt"), row("/abs.txt")]);
  assert.equal(dirCount, 4); // a, z, z/y, win
  assert.deepEqual(root.children!.map((n) => n.name), ["a", "win", "z", "abs.txt", "b.txt"]);
  assert.equal(root.children![0].entry, 2, "explicit dir entry keeps its index");
});

test("visibleRows only descends into expanded folders", () => {
  const { root } = buildTree([row("d/e/f.txt"), row("top.txt")]);
  assert.deepEqual(visibleRows(root, new Set()).map((r) => r.node.path), ["d", "top.txt"]);
  const open = visibleRows(root, new Set(["d", "d/e"]));
  assert.deepEqual(open.map((r) => [r.node.path, r.depth]), [["d", 0], ["d/e", 1], ["d/e/f.txt", 2], ["top.txt", 0]]);
});

test("100k entries build quickly", () => {
  const rows = Array.from({ length: 100_000 }, (_, i) => row(`d${i % 1000}/f${i}.txt`));
  const t = performance.now();
  const { dirCount } = buildTree(rows);
  assert.equal(dirCount, 1000);
  assert.ok(performance.now() - t < 2000, "buildTree too slow");
});

test("selection helpers: totals, subtree entries, per-folder counts", async () => {
  const { selectionCounts, subtreeEntries } = await import("../src/tree.ts");
  const { root } = buildTree([row("a/", true), row("a/x.txt"), row("a/b/y.txt"), row("top.txt")]);
  const a = root.children![0];
  assert.equal(a.total, 3);
  assert.deepEqual(subtreeEntries(a).sort(), [0, 1, 2]);
  const counts = selectionCounts(root, new Set([2, 3]));
  assert.deepEqual(counts.get(a), [1, 3]);
  assert.deepEqual(counts.get(root), [2, 4]);
});

test("filterRows keeps matches and their folders, and scopes selection to them", async () => {
  const { filterRows, subtreeEntries } = await import("../src/tree.ts");
  const { root } = buildTree([row("docs/a.txt"), row("docs/b.jpg"), row("img/c.JPG"), row("readme.md")]);
  const { rows, keep } = filterRows(root, "jpg");
  assert.deepEqual(rows.map((r) => [r.node.path, r.depth]), [["docs", 0], ["docs/b.jpg", 1], ["img", 0], ["img/c.JPG", 1]]);
  assert.deepEqual(subtreeEntries(root, keep).sort(), [1, 2], "select-all while filtering picks only matches");
  assert.equal(filterRows(root, "nothing").rows.length, 0);
});
