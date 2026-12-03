import { useEffect, useRef, useState } from "react";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import * as api from "./api";
import type { ArchiveInfo, ProgressMsg, ReportMsg } from "./api";
import { Home } from "./screens/Home";
import { ArchiveView } from "./screens/ArchiveView";
import { ProgressView } from "./screens/ProgressView";
import { Done } from "./screens/Done";
import "./App.css";

type Screen =
  | { kind: "home"; error?: string }
  | { kind: "archive"; info: ArchiveInfo; error?: string }
  | { kind: "progress"; info: ArchiveInfo; progress?: ProgressMsg; cancelling: boolean }
  | { kind: "done"; info: ArchiveInfo; report: ReportMsg };

export default function App() {
  const [screen, setScreen] = useState<Screen>({ kind: "home" });
  const [opening, setOpening] = useState(false);
  const screenRef = useRef(screen);
  screenRef.current = screen;

  const openPath = async (path: string) => {
    if (screenRef.current.kind === "progress") return;
    setOpening(true);
    try {
      setScreen({ kind: "archive", info: await api.openArchive(path) });
    } catch (e) {
      setScreen({ kind: "home", error: api.errorText(e) });
    } finally {
      setOpening(false);
    }
  };

  const extract = async (info: ArchiveInfo) => {
    setScreen({ kind: "progress", info, cancelling: false });
    try {
      const report = await api.extractAll(info.defaultDest, (progress) =>
        setScreen((s) => (s.kind === "progress" ? { ...s, progress } : s)),
      );
      setScreen({ kind: "done", info, report });
    } catch (e) {
      setScreen({ kind: "archive", info, error: api.errorText(e) });
    }
  };

  const cancel = () => {
    setScreen((s) => (s.kind === "progress" ? { ...s, cancelling: true } : s));
    api.cancel();
  };

  // Drag and drop anywhere in the window, plus an archive given on the command line.
  useEffect(() => {
    api.initialPath().then((p) => {
      if (p) openPath(p);
    });
    const unlisten = getCurrentWebview().onDragDropEvent((e) => {
      if (e.payload.type === "drop" && e.payload.paths.length > 0) openPath(e.payload.paths[0]);
    });
    return () => {
      unlisten.then((f) => f());
    };
  }, []);

  switch (screen.kind) {
    case "home":
      return <Home onOpen={openPath} busy={opening} error={screen.error} />;
    case "archive":
      return <ArchiveView info={screen.info} error={screen.error} onExtract={() => extract(screen.info)} onClose={() => setScreen({ kind: "home" })} />;
    case "progress":
      return <ProgressView name={screen.info.name} progress={screen.progress} cancelling={screen.cancelling} onCancel={cancel} />;
    case "done":
      return <Done report={screen.report} onBack={() => setScreen({ kind: "archive", info: screen.info })} onHome={() => setScreen({ kind: "home" })} />;
  }
}
