import { revealItemInDir } from "@tauri-apps/plugin-opener";
import * as api from "../api";
import { clearRecents, type Recent } from "../prefs";
import { ThemeToggle } from "../components/ThemeToggle";

interface Props {
  onPick: () => void;
  onOpen: (path: string) => void;
  busy: boolean;
  error?: string;
  recents: Recent[];
  onRecentsChange: (r: Recent[]) => void;
}

export function Home({ onPick, onOpen, busy, error, recents, onRecentsChange }: Props) {
  const openLogs = async () => {
    try {
      await revealItemInDir(await api.logDir());
    } catch {
      // No log folder yet: nothing to show.
    }
  };

  return (
    <main className="home">
      <div className="home-corner">
        <ThemeToggle />
      </div>
      <div className="dropzone">
        <div className="drop-icon" aria-hidden>🗜️</div>
        <h1>Drop an archive here</h1>
        <p className="muted formats">ZIP · 7z · RAR · TAR · gzip · bzip2 · xz · zstd</p>
        <p className="muted">or</p>
        <button className="primary" onClick={onPick} disabled={busy} title="Ctrl+O">
          {busy ? "Opening…" : "Open archive"}
        </button>
      </div>
      {error && (
        <p className="error" role="alert">
          {error}
        </p>
      )}
      {recents.length > 0 && (
        <section className="recents" aria-label="Recent archives">
          <header>
            <h2>Recent</h2>
            <button className="link" onClick={() => onRecentsChange(clearRecents())}>Clear</button>
          </header>
          <ul>
            {recents.map((r) => (
              <li key={r.path}>
                <button className="recent" onClick={() => onOpen(r.path)} disabled={busy} title={r.path}>
                  <span>{r.name}</span>
                  <span className="muted">{r.path}</span>
                </button>
              </li>
            ))}
          </ul>
        </section>
      )}
      <footer className="home-footer">
        <button className="link" onClick={openLogs}>Open log folder</button>
      </footer>
    </main>
  );
}
