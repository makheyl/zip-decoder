import { open } from "@tauri-apps/plugin-dialog";

export function Home({ onOpen, busy, error }: { onOpen: (path: string) => void; busy: boolean; error?: string }) {
  const pick = async () => {
    const path = await open({ multiple: false, directory: false, filters: [{ name: "ZIP archives", extensions: ["zip", "jar", "apk"] }, { name: "All files", extensions: ["*"] }] });
    if (typeof path === "string") onOpen(path);
  };

  return (
    <main className="home">
      <div className="dropzone">
        <div className="drop-icon" aria-hidden>🗜️</div>
        <h1>Drop a ZIP archive here</h1>
        <p className="muted">or</p>
        <button className="primary" onClick={pick} disabled={busy}>
          {busy ? "Opening…" : "Open archive"}
        </button>
      </div>
      {error && (
        <p className="error" role="alert">
          {error}
        </p>
      )}
    </main>
  );
}
