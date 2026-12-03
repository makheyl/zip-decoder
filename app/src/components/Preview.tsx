import { useEffect, useState } from "react";
import * as api from "../api";
import type { EntryRow } from "../api";

const TEXT_CAP = 256 * 1024;
const IMAGE_CAP = 20 * 1024 * 1024;
const IMAGE_TYPES: Record<string, string> = {
  png: "image/png", jpg: "image/jpeg", jpeg: "image/jpeg", gif: "image/gif", webp: "image/webp",
  bmp: "image/bmp", ico: "image/x-icon", avif: "image/avif", svg: "image/svg+xml",
};

type State =
  | { kind: "loading" }
  | { kind: "text"; text: string; truncated: boolean }
  | { kind: "image"; url: string }
  | { kind: "message"; text: string };

/** Quick look at one file inside the archive, without extracting it. */
export function Preview({ index, entry, onClose }: { index: number; entry: EntryRow; onClose: () => void }) {
  const [name, size, , , encrypted] = entry;
  const ext = name.slice(name.lastIndexOf(".") + 1).toLowerCase();
  const mime = IMAGE_TYPES[ext];
  const [state, setState] = useState<State>({ kind: "loading" });

  useEffect(() => {
    let stale = false;
    let url: string | undefined;
    if (encrypted) {
      setState({ kind: "message", text: "This file is encrypted. Extract it to view it." });
    } else if (mime && size > IMAGE_CAP) {
      setState({ kind: "message", text: "This image is too large to preview." });
    } else {
      setState({ kind: "loading" });
      api
        .preview(index, mime ? IMAGE_CAP : TEXT_CAP)
        .then((buf) => {
          if (stale) return;
          const bytes = new Uint8Array(buf);
          if (mime) {
            url = URL.createObjectURL(new Blob([bytes], { type: mime }));
            setState({ kind: "image", url });
          } else if (bytes.subarray(0, 8192).includes(0)) {
            setState({ kind: "message", text: "Binary file. No preview available." });
          } else {
            setState({ kind: "text", text: new TextDecoder().decode(bytes), truncated: size > bytes.length });
          }
        })
        .catch((e) => !stale && setState({ kind: "message", text: api.errorText(e) }));
    }
    return () => {
      stale = true;
      if (url) URL.revokeObjectURL(url);
    };
  }, [index]);

  return (
    <aside className="preview" aria-label="Preview">
      <header>
        <h2 title={name}>{name.slice(name.lastIndexOf("/") + 1)}</h2>
        <button className="small" onClick={onClose} aria-label="Close preview">✕</button>
      </header>
      <p className="muted">{api.formatBytes(size)}</p>
      {state.kind === "loading" && <p className="muted">Loading…</p>}
      {state.kind === "message" && <p className="muted">{state.text}</p>}
      {state.kind === "image" && <img src={state.url} alt={name} />}
      {state.kind === "text" && (
        <>
          <pre>{state.text}</pre>
          {state.truncated && <p className="muted">Showing the first {api.formatBytes(TEXT_CAP)}.</p>}
        </>
      )}
    </aside>
  );
}
