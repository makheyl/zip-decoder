import { formatBytes, type ProgressMsg } from "../api";

function formatDuration(s: number): string {
  if (!isFinite(s)) return "—";
  const m = Math.floor(s / 60);
  return m > 0 ? `${m} min ${Math.round(s % 60)} s` : `${Math.max(1, Math.round(s))} s`;
}

export function ProgressView({ title, progress, cancelling, onCancel }: { title: string; progress?: ProgressMsg; cancelling: boolean; onCancel: () => void }) {
  const p = progress;
  const fraction = p && p.bytesTotal > 0 ? p.bytesDone / p.bytesTotal : p && p.entriesTotal > 0 ? p.entriesDone / p.entriesTotal : 0;
  const secs = p ? p.elapsedMs / 1000 : 0;
  const speed = p && secs > 0 ? p.bytesDone / secs : 0;
  const eta = p && speed > 0 ? (p.bytesTotal - p.bytesDone) / speed : Infinity;
  // For archives of tiny files MB/s reads 0.0; files per second says more.
  const filesPerSec = p && secs > 0 ? p.entriesDone / secs : 0;
  const speedText = speed >= 1e6 ? `${(speed / 1e6).toFixed(1)} MB/s` : filesPerSec > 0 ? `${Math.round(filesPerSec).toLocaleString()} files/s` : "—";

  return (
    <main className="progress">
      <h1>{title}</h1>
      <progress value={fraction} max={1} aria-label="Progress" />
      <p className="pct">{Math.floor(fraction * 100)}%</p>
      <p className="current" title={p?.current}>{p?.current || "Starting…"}</p>
      <dl className="stats">
        <div><dt>Files</dt><dd>{p ? `${p.entriesDone.toLocaleString()} / ${p.entriesTotal.toLocaleString()}` : "—"}</dd></div>
        <div><dt>Data</dt><dd>{p ? `${formatBytes(p.bytesDone)} / ${formatBytes(p.bytesTotal)}` : "—"}</dd></div>
        <div><dt>Speed</dt><dd>{speedText}</dd></div>
        <div><dt>Time left</dt><dd>{formatDuration(eta)}</dd></div>
      </dl>
      <button onClick={onCancel} disabled={cancelling} title="Esc">{cancelling ? "Cancelling…" : "Cancel"}</button>
    </main>
  );
}
