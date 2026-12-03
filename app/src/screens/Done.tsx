import { revealItemInDir } from "@tauri-apps/plugin-opener";
import { formatBytes, type ReportMsg } from "../api";
import type { JobMode } from "../App";

const MAX_LISTED = 500;

export function Done({ mode, report, onBack, onHome }: { mode: JobMode; report: ReportMsg; onBack: () => void; onHome: () => void }) {
  const problems = [...report.failed.map((i) => ({ ...i, kind: "Failed" })), ...report.skipped.map((i) => ({ ...i, kind: "Skipped" }))];
  const renamed = report.renamed;
  const test = mode === "test";
  const title = report.cancelled
    ? test ? "Test cancelled" : "Extraction cancelled"
    : problems.length
      ? test ? "Test found problems" : "Extracted with problems"
      : test ? "Test passed: no errors found" : "Extraction complete";

  return (
    <main className="done">
      <h1>{title}</h1>
      <dl className="stats">
        <div><dt>{test ? "Verified" : "Extracted"}</dt><dd>{report.ok.toLocaleString()}</dd></div>
        <div><dt>Skipped</dt><dd>{report.skipped.length.toLocaleString()}</dd></div>
        <div><dt>Failed</dt><dd>{report.failed.length.toLocaleString()}</dd></div>
        <div><dt>Data</dt><dd>{formatBytes(report.bytes)}</dd></div>
      </dl>
      {!test && <p className="muted dest">{report.dest}</p>}
      <div className="actions">
        {!test && <button className="primary" onClick={() => revealItemInDir(report.dest)}>Open folder</button>}
        <button onClick={onBack}>Back to archive</button>
        <button onClick={onHome}>Open another</button>
      </div>
      {renamed.length > 0 && (
        <section className="issues" aria-label="Renamed files">
          <h2>Renamed</h2>
          <p className="muted">These names aren't allowed on this system, so the files were saved under a safe name.</p>
          <ul>
            {renamed.slice(0, MAX_LISTED).map((r, i) => (
              <li key={i}>{r.name} <span className="muted">→ {r.reason}</span></li>
            ))}
          </ul>
          {renamed.length > MAX_LISTED && <p className="muted">…and {(renamed.length - MAX_LISTED).toLocaleString()} more</p>}
        </section>
      )}
      {problems.length > 0 && (
        <section className="issues" aria-label="Problems">
          <h2>Problems</h2>
          <ul>
            {problems.slice(0, MAX_LISTED).map((p, i) => (
              <li key={i}><strong>{p.kind}:</strong> {p.name} <span className="muted">— {p.reason}</span></li>
            ))}
          </ul>
          {problems.length > MAX_LISTED && <p className="muted">…and {(problems.length - MAX_LISTED).toLocaleString()} more</p>}
        </section>
      )}
    </main>
  );
}
