import { useEffect, useMemo, useRef, useState } from "react";
import { useVirtualizer } from "@tanstack/react-virtual";
import { formatBytes, type EntryRow } from "../api";
import { filterRows, selectionCounts, subtreeEntries, visibleRows, type TreeNode } from "../tree";

const ROW_HEIGHT = 30;

type CheckState = "on" | "off" | "mixed";

interface Props {
  entries: EntryRow[];
  root: TreeNode;
  selected: Set<number>;
  /** Select or clear these entry indices. */
  onSelect: (entries: number[], on: boolean) => void;
  /** Show only names containing this (folders on the way are shown expanded). */
  query: string;
  /** Entry shown in the preview pane. */
  focused: number | null;
  onFocus: (entry: number) => void;
}

export function FileTree({ entries, root, selected, onSelect, query, focused, onFocus }: Props) {
  const [expanded, setExpanded] = useState<Set<string>>(() => new Set());
  const filtered = useMemo(() => (query ? filterRows(root, query) : null), [root, query]);
  const rows = useMemo(() => filtered?.rows ?? visibleRows(root, expanded), [filtered, root, expanded]);
  const counts = useMemo(() => selectionCounts(root, selected, filtered?.keep), [root, selected, filtered]);
  const scrollRef = useRef<HTMLDivElement>(null);
  const virtualizer = useVirtualizer({ count: rows.length, getScrollElement: () => scrollRef.current, estimateSize: () => ROW_HEIGHT, overscan: 20 });

  const toggle = (path: string) =>
    setExpanded((prev) => {
      const next = new Set(prev);
      if (!next.delete(path)) next.add(path);
      return next;
    });

  useEffect(() => virtualizer.scrollToOffset(0), [query]);

  const checkState = (node: TreeNode): CheckState => {
    if (!node.isDir) return selected.has(node.entry!) ? "on" : "off";
    const [sel, total] = counts.get(node) ?? [0, 0];
    return sel === 0 ? "off" : sel === total ? "on" : "mixed";
  };
  // While filtering, a folder's checkbox covers only the matching files inside it.
  const toggleNode = (node: TreeNode, on: boolean) => onSelect(subtreeEntries(node, filtered?.keep), on);
  const rootState = checkState(root);

  return (
    <div className="tree" role="treegrid" aria-label="Archive contents" aria-rowcount={rows.length} aria-multiselectable>
      <div className="tree-row tree-head" role="row">
        <span role="columnheader">
          <Check state={rootState} label={query ? "Select all matches" : "Select all"} onChange={(on) => toggleNode(root, on)} />
        </span>
        <span role="columnheader">Name</span>
        <span role="columnheader" className="num">Size</span>
        <span role="columnheader" className="num">Compressed</span>
        <span role="columnheader">Modified</span>
        <span role="columnheader">Method</span>
        <span role="columnheader" aria-label="Encrypted" />
      </div>
      {query && rows.length === 0 && <p className="muted empty">No files match "{query}".</p>}
      <div className="tree-body" ref={scrollRef}>
        <div style={{ height: virtualizer.getTotalSize(), position: "relative" }}>
          {virtualizer.getVirtualItems().map((v) => {
            const { node, depth } = rows[v.index];
            const e = node.entry !== undefined ? entries[node.entry] : undefined;
            const open = filtered !== null || expanded.has(node.path);
            const state = checkState(node);
            return (
              <div
                key={node.path}
                className={node.entry !== undefined && node.entry === focused && !node.isDir ? "tree-row focused" : "tree-row"}
                role="row"
                aria-level={depth + 1}
                aria-expanded={node.isDir ? open : undefined}
                aria-selected={state === "on"}
                style={{ position: "absolute", top: 0, left: 0, right: 0, height: ROW_HEIGHT, transform: `translateY(${v.start}px)` }}
              >
                <span role="gridcell">
                  <Check state={state} label={`Select ${node.name}`} onChange={(on) => toggleNode(node, on)} />
                </span>
                <span role="gridcell" className="name" style={{ paddingLeft: `${depth * 1.25}rem` }}>
                  {node.isDir ? (
                    <button className="chevron" onClick={() => toggle(node.path)} aria-label={`${open ? "Collapse" : "Expand"} ${node.name}`}>
                      {open ? "▾" : "▸"}
                    </button>
                  ) : (
                    <span className="chevron" aria-hidden />
                  )}
                  <span aria-hidden>{node.isDir ? "📁" : "📄"}</span>
                  {node.isDir ? (
                    <span className="label" onClick={() => !filtered && toggle(node.path)}>{node.name}</span>
                  ) : (
                    <button className="label" onClick={() => onFocus(node.entry!)} title="Preview">{node.name}</button>
                  )}
                </span>
                <span role="gridcell" className="num">{e && !node.isDir ? formatBytes(e[1]) : ""}</span>
                <span role="gridcell" className="num">{e && !node.isDir ? formatBytes(e[2]) : ""}</span>
                <span role="gridcell">{e?.[6] ?? ""}</span>
                <span role="gridcell">{e && !node.isDir ? e[3] : ""}</span>
                <span role="gridcell" aria-label={e?.[4] ? "Encrypted" : undefined}>{e?.[4] ? "🔒" : ""}</span>
              </div>
            );
          })}
        </div>
      </div>
    </div>
  );
}

function Check({ state, label, onChange }: { state: CheckState; label: string; onChange: (on: boolean) => void }) {
  return (
    <input
      type="checkbox"
      aria-label={label}
      checked={state === "on"}
      ref={(el) => {
        if (el) el.indeterminate = state === "mixed";
      }}
      onChange={() => onChange(state !== "on")}
    />
  );
}
