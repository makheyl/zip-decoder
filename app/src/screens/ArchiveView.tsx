import { useDeferredValue, useMemo, useState } from "react";
import { open } from "@tauri-apps/plugin-dialog";
import { ENCODINGS, formatBytes, type ArchiveInfo } from "../api";
import { buildTree } from "../tree";
import { FileTree } from "../components/FileTree";
import { Preview } from "../components/Preview";
import { ThemeToggle } from "../components/ThemeToggle";

interface Props {
  info: ArchiveInfo;
  dest: string;
  onDestChange: (dest: string) => void;
  selected: Set<number>;
  onSelectedChange: (selected: Set<number>) => void;
  onExtract: () => void;
  onTest: () => void;
  /** Present when the archive has encrypted entries: opens password recovery. */
  onRecover?: () => void;
  onClose: () => void;
  error?: string;
  encoding: string | null;
  onEncodingChange: (encoding: string | null) => void;
}

export function ArchiveView({ info, dest, onDestChange, selected, onSelectedChange, onExtract, onTest, onRecover, onClose, error, encoding, onEncodingChange }: Props) {
  const tree = useMemo(() => buildTree(info.entries), [info.entries]);
  const ratio = info.totalSize > 0 ? Math.max(0, Math.round((1 - info.compressedSize / info.totalSize) * 100)) : 0;

  const [query, setQuery] = useState("");
  const deferredQuery = useDeferredValue(query.trim());
  const [focused, setFocused] = useState<number | null>(null);

  const select = (entries: number[], on: boolean) => {
    const next = new Set(selected);
    for (const i of entries) {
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
        <input
          id="filter"
          type="search"
          placeholder="Filter files (Ctrl+F)"
          aria-label="Filter files by name"
          value={query}
          onChange={(e) => setQuery(e.target.value)}
        />
        <ThemeToggle />
        <button onClick={onTest} title="Check every file for errors without extracting">Test</button>
        {onRecover && <button onClick={onRecover} title="Recover a lost password for this archive">Recover password</button>}
        {selected.size > 0 && <button onClick={() => onSelectedChange(new Set())}>Clear selection</button>}
        <button className="primary" onClick={onExtract} title="Ctrl+E">
          {selected.size > 0 ? `Extract selected (${selected.size.toLocaleString()})` : "Extract all"}
        </button>
      </header>
      <section className="summary" aria-label="Archive summary">
        <div><span className="muted">Format</span> {info.format}</div>
        <div><span className="muted">Files</span> {info.fileCount.toLocaleString()}</div>
        <div><span className="muted">Folders</span> {tree.dirCount.toLocaleString()}</div>
        <div><span className="muted">Size</span> {formatBytes(info.totalSize)}</div>
        <div><span className="muted">Compressed</span> {formatBytes(info.compressedSize)} ({ratio}% saved)</div>
        {info.parts > 1 && <div><span className="muted">Split into</span> {info.parts} parts</div>}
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
          This archive is damaged. Only the files that could be read are listed, and some may be incomplete or fail to extract.
        </p>
      )}
      {error && <p className="error" role="alert">{error}</p>}
      <div className="archive-body">
        <FileTree entries={info.entries} root={tree.root} selected={selected} onSelect={select} query={deferredQuery} focused={focused} onFocus={setFocused} />
        {focused !== null && <Preview key={focused} index={focused} entry={info.entries[focused]} onClose={() => setFocused(null)} />}
      </div>
    </main>
  );
}
