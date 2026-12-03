import { useMemo, useRef, useState } from "react";
import { useVirtualizer } from "@tanstack/react-virtual";
import { formatBytes, type EntryRow } from "../api";
import { visibleRows, type TreeNode } from "../tree";

const ROW_HEIGHT = 30;

export function FileTree({ entries, root }: { entries: EntryRow[]; root: TreeNode }) {
  const [expanded, setExpanded] = useState<Set<string>>(() => new Set());
  const rows = useMemo(() => visibleRows(root, expanded), [root, expanded]);
  const scrollRef = useRef<HTMLDivElement>(null);
  const virtualizer = useVirtualizer({ count: rows.length, getScrollElement: () => scrollRef.current, estimateSize: () => ROW_HEIGHT, overscan: 20 });

  const toggle = (path: string) =>
    setExpanded((prev) => {
      const next = new Set(prev);
      if (!next.delete(path)) next.add(path);
      return next;
    });

  return (
    <div className="tree" role="treegrid" aria-label="Archive contents" aria-rowcount={rows.length}>
      <div className="tree-row tree-head" role="row">
        <span role="columnheader">Name</span>
        <span role="columnheader" className="num">Size</span>
        <span role="columnheader" className="num">Compressed</span>
        <span role="columnheader">Modified</span>
        <span role="columnheader">Method</span>
        <span role="columnheader" aria-label="Encrypted" />
      </div>
      <div className="tree-body" ref={scrollRef}>
        <div style={{ height: virtualizer.getTotalSize(), position: "relative" }}>
          {virtualizer.getVirtualItems().map((v) => {
            const { node, depth } = rows[v.index];
            const e = node.entry !== undefined ? entries[node.entry] : undefined;
            const open = expanded.has(node.path);
            return (
              <div
                key={node.path}
                className="tree-row"
                role="row"
                aria-level={depth + 1}
                aria-expanded={node.isDir ? open : undefined}
                style={{ position: "absolute", top: 0, left: 0, right: 0, height: ROW_HEIGHT, transform: `translateY(${v.start}px)` }}
              >
                <span role="gridcell" className="name" style={{ paddingLeft: `${depth * 1.25 + 0.5}rem` }}>
                  {node.isDir ? (
                    <button className="chevron" onClick={() => toggle(node.path)} aria-label={`${open ? "Collapse" : "Expand"} ${node.name}`}>
                      {open ? "▾" : "▸"}
                    </button>
                  ) : (
                    <span className="chevron" aria-hidden />
                  )}
                  <span aria-hidden>{node.isDir ? "📁" : "📄"}</span> {node.name}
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
