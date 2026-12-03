import { useMemo } from "react";
import { open } from "@tauri-apps/plugin-dialog";
import { ENCODINGS, formatBytes, type ArchiveInfo } from "../api";
import { buildTree, subtreeEntries, type TreeNode } from "../tree";
import { FileTree } from "../components/FileTree";

interface Props {
  info: ArchiveInfo;
  dest: string;
  onDestChange: (dest: string) => void;
  selected: Set<number>;
  onSelectedChange: (selected: Set<number>) => void;
  onExtract: () => void;
  onClose: () => void;
  error?: string;
  encoding: string | null;
  onEncodingChange: (encoding: string | null) => void;
}

export function ArchiveView({ info, dest, onDestChange, selected, onSelectedChange, onExtract, onClose, error, encoding, onEncodingChange }: Props) {
  const tree = useMemo(() => buildTree(info.entries), [info.entries]);
  const ratio = info.totalSize > 0 ? Math.max(0, Math.round((1 - info.compressedSize / info.totalSize) * 100)) : 0;

  const toggle = (node: TreeNode, on: boolean) => {
    const next = new Set(selected);
    for (const i of subtreeEntries(node)) {
      if (on) next.add(i);
      else next.delete(i);
    }
    onSelectedChange(next);
  };

  const pickDest = async () => {
    const dir = await open({ directory: true, multiple: false, defaultPath: dest });
    if (typeof dir === "string") onDestChange(dir);
  };

  return (
    <main className="archive">
      <header className="toolbar">
        <button onClick={onClose} aria-label="Close archive">← Back</button>
        <h1 title={info.path}>{info.name}</h1>
        {selected.size > 0 && <button onClick={() => onSelectedChange(new Set())}>Clear selection</button>}
        <button className="primary" onClick={onExtract}>
          {selected.size > 0 ? `Extract selected (${selected.size.toLocaleString()})` : "Extract all"}
        </button>
      </header>
      <section className="summary" aria-label="Archive summary">
        <div><span className="muted">Files</span> {info.fileCount.toLocaleString()}</div>
        <div><span className="muted">Folders</span> {tree.dirCount.toLocaleString()}</div>
        <div><span className="muted">Size</span> {formatBytes(info.totalSize)}</div>
        <div><span className="muted">Compressed</span> {formatBytes(info.compressedSize)} ({ratio}% saved)</div>
        <div><span className="muted">Encrypted</span> {info.encryptedCount > 0 ? `${info.encryptedCount.toLocaleString()} entries` : "No"}</div>
        <div className="dest">
          <span className="muted">Extract to</span> <span title={dest}>{dest}</span>
          <button className="small" onClick={pickDest}>Change…</button>
        </div>
        <div>
          <label>
            <span className="muted">Filename encoding</span>{" "}
            <select value={encoding ?? ""} onChange={(e) => onEncodingChange(e.target.value || null)}>
              {ENCODINGS.map((enc) => (
                <option key={enc.label ?? ""} value={enc.label ?? ""}>{enc.name}</option>
              ))}
            </select>
          </label>
        </div>
        {info.comment && <div className="comment"><span className="muted">Comment</span> {info.comment}</div>}
      </section>
      {info.recovered && (
        <p className="warning" role="status">
          This archive is damaged: its index is missing, so these files were found by scanning it. Some may be incomplete or fail to extract.
        </p>
      )}
      {error && <p className="error" role="alert">{error}</p>}
      <FileTree entries={info.entries} root={tree.root} selected={selected} onToggle={toggle} />
    </main>
  );
}
