import { useEffect, useRef, useState } from "react";
import { open } from "@tauri-apps/plugin-dialog";
import * as api from "../api";
import { CHARSETS } from "../api";
import { Modal } from "./Modal";

type Phase =
  | { kind: "config" }
  | { kind: "running"; progress?: api.RecoverProgressMsg }
  | { kind: "found"; password: string }
  | { kind: "notFound" };

const CHARSET_OPTIONS: { key: keyof typeof CHARSETS; label: string }[] = [
  { key: "digits", label: "Digits (0-9)" },
  { key: "lower", label: "Lowercase (a-z)" },
  { key: "upper", label: "Uppercase (A-Z)" },
  { key: "symbols", label: "Symbols" },
];

function num(n: number): string {
  return n.toLocaleString();
}

function duration(secs: number): string {
  if (!isFinite(secs)) return "unknown";
  if (secs < 1) return "under a second";
  const units: [number, string][] = [[31536000, "year"], [86400, "day"], [3600, "hour"], [60, "minute"], [1, "second"]];
  for (const [size, name] of units) {
    if (secs >= size) {
      const v = Math.round(secs / size);
      return `${num(v)} ${name}${v === 1 ? "" : "s"}`;
    }
  }
  return "under a second";
}

/** Recover a forgotten password for an archive you own. */
export function RecoverDialog({
  path,
  encoding,
  onClose,
  onUse,
}: {
  path: string;
  encoding: string | null;
  onClose: () => void;
  onUse: (password: string) => void;
}) {
  const [phase, setPhase] = useState<Phase>({ kind: "config" });
  const [wordlist, setWordlist] = useState<string | null>(null);
  const [sets, setSets] = useState<Record<keyof typeof CHARSETS, boolean>>({ digits: true, lower: true, upper: false, symbols: false });
  const [maxLen, setMaxLen] = useState(4);
  const [estimate, setEstimate] = useState<number | null | undefined>(undefined);
  const [error, setError] = useState<string>();

  const charset = CHARSET_OPTIONS.filter((o) => sets[o.key]).map((o) => CHARSETS[o.key]).join("");
  const minLen = 1;
  const running = phase.kind === "running";

  // Keep the "before you start" estimate current.
  useEffect(() => {
    if (phase.kind !== "config") return;
    let stale = false;
    api.recoverEstimate(charset, minLen, maxLen, wordlist !== null).then((n) => {
      if (!stale) setEstimate(n);
    });
    return () => {
      stale = true;
    };
  }, [charset, maxLen, wordlist, phase.kind]);

  const pickWordlist = async () => {
    const file = await open({ multiple: false, directory: false, filters: [{ name: "Text", extensions: ["txt", "lst", "dic"] }, { name: "All files", extensions: ["*"] }] });
    if (typeof file === "string") setWordlist(file);
  };

  const start = async () => {
    setError(undefined);
    setPhase({ kind: "running" });
    try {
      const result = await api.recoverPassword(path, encoding, wordlist, charset, minLen, maxLen, (progress) =>
        setPhase((p) => (p.kind === "running" ? { ...p, progress } : p)),
      );
      if (result.found !== null) setPhase({ kind: "found", password: result.found });
      else if (result.cancelled) setPhase({ kind: "config" });
      else setPhase({ kind: "notFound" });
    } catch (e) {
      setError(api.errorText(e));
      setPhase({ kind: "config" });
    }
  };

  const cancel = () => api.cancel();

  return (
    <Modal title="Recover password" onEscape={running ? () => {} : onClose}>
      {phase.kind === "config" && (
        <>
          <p className="muted">For an archive you own but have lost the password to. This tries a built-in list of common passwords, a wordlist file you choose, and combinations of characters up to the length below.</p>

          <fieldset className="recover-sets">
            <legend>Brute-force characters</legend>
            {CHARSET_OPTIONS.map((o) => (
              <label key={o.key} className="check">
                <input type="checkbox" checked={sets[o.key]} onChange={(e) => setSets({ ...sets, [o.key]: e.target.checked })} />
                {o.label}
              </label>
            ))}
            <label className="recover-len">
              Up to length
              <input type="number" min={1} max={12} value={maxLen} onChange={(e) => setMaxLen(Math.max(1, Math.min(12, Number(e.target.value) || 1)))} />
            </label>
          </fieldset>

          <div className="recover-wordlist">
            <button onClick={pickWordlist}>Choose wordlist…</button>
            {wordlist && (
              <span className="muted" title={wordlist}>
                {wordlist.split(/[\\/]/).pop()} <button className="link" onClick={() => setWordlist(null)}>remove</button>
              </span>
            )}
          </div>

          <RecoverEstimate estimate={estimate} />
          {error && <p className="error" role="alert">{error}</p>}
          <div className="actions">
            <button className="primary" data-autofocus onClick={start}>Start</button>
            <button onClick={onClose}>Cancel</button>
          </div>
        </>
      )}

      {phase.kind === "running" && <RecoverRunning progress={phase.progress} onCancel={cancel} />}

      {phase.kind === "found" && (
        <>
          <p>Password found:</p>
          <p className="recover-password">{phase.password}</p>
          <div className="actions">
            <button className="primary" data-autofocus onClick={() => onUse(phase.password)}>Open with this password</button>
            <button onClick={() => navigator.clipboard?.writeText(phase.password)}>Copy</button>
            <button onClick={onClose}>Close</button>
          </div>
        </>
      )}

      {phase.kind === "notFound" && (
        <>
          <p>No password found.</p>
          <p className="muted">Try a larger wordlist, add more character types, or increase the length. Long or unusual passwords may be out of reach.</p>
          <div className="actions">
            <button className="primary" data-autofocus onClick={() => setPhase({ kind: "config" })}>Back</button>
            <button onClick={onClose}>Close</button>
          </div>
        </>
      )}
    </Modal>
  );
}

function RecoverEstimate({ estimate }: { estimate: number | null | undefined }) {
  if (estimate === undefined) return null;
  if (estimate === null) {
    return <p className="muted recover-estimate">A large number of combinations — this may take a very long time. 7z, RAR and AES ZIP files are especially slow to try.</p>;
  }
  return (
    <p className="muted recover-estimate">
      About {num(estimate)} passwords to try. 7z, RAR and AES ZIP files allow only a few thousand guesses a second, so large searches can take a very long time.
    </p>
  );
}

function RecoverRunning({ progress, onCancel }: { progress?: api.RecoverProgressMsg; onCancel: () => void }) {
  const started = useRef(Date.now());
  const p = progress;
  const secs = p ? p.elapsedMs / 1000 : 0;
  const rate = p && secs > 0 ? p.tried / secs : 0;
  const fraction = p && p.total ? Math.min(1, p.tried / p.total) : undefined;
  const eta = p && p.total && rate > 0 ? (p.total - p.tried) / rate : Infinity;
  void started;
  return (
    <>
      <p className="muted">Trying passwords… you can keep this running or cancel.</p>
      {fraction !== undefined ? <progress value={fraction} max={1} aria-label="Recovery progress" /> : <progress aria-label="Recovery progress" />}
      <dl className="stats">
        <div><dt>Tried</dt><dd>{p ? num(p.tried) : "—"}{p?.total ? ` / ${num(p.total)}` : ""}</dd></div>
        <div><dt>Rate</dt><dd>{rate > 0 ? `${num(Math.round(rate))}/s` : "—"}</dd></div>
        <div><dt>Time left</dt><dd>{p?.total ? duration(eta) : "unknown"}</dd></div>
      </dl>
      <p className="current muted" title={p?.current}>{p?.current ? `Now trying: ${p.current}` : "Starting…"}</p>
      <div className="actions">
        <button data-autofocus onClick={onCancel}>Cancel</button>
      </div>
    </>
  );
}
