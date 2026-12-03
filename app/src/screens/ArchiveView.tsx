import { useMemo } from "react";
import { formatBytes, type ArchiveInfo } from "../api";
import { buildTree } from "../tree";
import { FileTree } from "../components/FileTree";

export function ArchiveView({ info, onExtract, onClose, error }: { info: ArchiveInfo; onExtract: () => void; onClose: () => void; error?: string }) {
  const tree = useMemo(() => buildTree(info.entries), [info.entries]);
  const ratio = info.totalSize > 0 ? Math.round((1 - info.compressedSize / info.totalSize) * 100) : 0;
  return (
    <main className="archive">
      <header className="toolbar">
        <button onClick={onClose} aria-label="Close archive">← Back</button>
        <h1 title={info.path}>{info.name}</h1>
        <button className="primary" onClick={onExtract}>Extract all</button>
      </header>
      <section className="summary" aria-label="Archive summary">
        <div><span className="muted">Files</span> {info.fileCount.toLocaleString()}</div>
        <div><span className="muted">Folders</span> {tree.dirCount.toLocaleString()}</div>
        <div><span className="muted">Size</span> {formatBytes(info.totalSize)}</div>
        <div><span className="muted">Compressed</span> {formatBytes(info.compressedSize)} ({ratio}% saved)</div>
        <div><span className="muted">Encrypted</span> {info.encryptedCount > 0 ? `${info.encryptedCount.toLocaleString()} entries` : "No"}</div>
        <div className="dest" title={info.defaultDest}><span className="muted">Extract to</span> {info.defaultDest}</div>
        {info.comment && <div className="comment"><span className="muted">Comment</span> {info.comment}</div>}
      </section>
      {error && <p className="error" role="alert">{error}</p>}
      <FileTree entries={info.entries} root={tree.root} />
    </main>
  );
}
