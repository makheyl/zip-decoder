import { useEffect, useRef, useState } from "react";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import * as api from "./api";
import type { ArchiveInfo, ProgressMsg, ReportMsg } from "./api";
import { Home } from "./screens/Home";
import { ArchiveView } from "./screens/ArchiveView";
import { ProgressView } from "./screens/ProgressView";
import { Done } from "./screens/Done";
import { PasswordDialog } from "./components/PasswordDialog";
import { ConflictDialog } from "./components/ConflictDialog";
import { BombDialog } from "./components/BombDialog";
import "./App.css";

/** A question the running job is waiting on. */
type Question = { kind: "conflict"; name: string } | { kind: "password"; name: string; wrong: boolean };

type Screen =
  | { kind: "home"; error?: string }
  | { kind: "archive"; info: ArchiveInfo; error?: string; bombWarning?: string }
  | { kind: "progress"; info: ArchiveInfo; progress?: ProgressMsg; question?: Question; cancelling: boolean }
  | { kind: "done"; info: ArchiveInfo; report: ReportMsg };

export default function App() {
  const [screen, setScreen] = useState<Screen>({ kind: "home" });
  const [opening, setOpening] = useState(false);
  // Per-archive choices; kept while moving between the archive, progress and results screens.
  const [dest, setDest] = useState("");
  const [selected, setSelected] = useState<Set<number>>(() => new Set());
  const [encoding, setEncoding] = useState<string | null>(null);
  const screenRef = useRef(screen);
  screenRef.current = screen;

  /** Open an archive. Re-opening the same one with another `enc` keeps the destination and selection. */
  const openPath = async (path: string, enc: string | null = null) => {
    if (screenRef.current.kind === "progress") return;
    const current = screenRef.current;
    const reopening = current.kind === "archive" && current.info.path === path;
    setOpening(true);
    try {
      const info = await api.openArchive(path, enc);
      setEncoding(enc);
      if (!reopening) {
        setDest(info.defaultDest);
        setSelected(new Set());
      }
      setScreen({ kind: "archive", info });
    } catch (e) {
      setScreen({ kind: "home", error: api.errorText(e) });
    } finally {
      setOpening(false);
    }
  };

  const updateProgress = (patch: Partial<Extract<Screen, { kind: "progress" }>>) =>
    setScreen((s) => (s.kind === "progress" ? { ...s, ...patch } : s));

  const extract = async (info: ArchiveInfo, allowBomb = false) => {
    setScreen({ kind: "progress", info, cancelling: false });
    const selection = selected.size > 0 ? [...selected].sort((a, b) => a - b) : null;
    try {
      const report = await api.extract(dest, selection, allowBomb, (e) => {
        if (e.kind === "progress") updateProgress({ progress: e });
        else if (e.kind === "askConflict") updateProgress({ question: { kind: "conflict", name: e.name } });
        else updateProgress({ question: { kind: "password", name: e.name, wrong: e.wrong } });
      });
      if (report.bombWarning) setScreen({ kind: "archive", info, bombWarning: report.bombWarning });
      else setScreen({ kind: "done", info, report });
    } catch (e) {
      setScreen({ kind: "archive", info, error: api.errorText(e) });
    }
  };

  const reply = (a: api.Answer) => {
    updateProgress({ question: undefined });
    api.answer(a);
  };

  const cancel = () => {
    updateProgress({ cancelling: true, question: undefined });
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
      return (
        <>
        <ArchiveView
          info={screen.info}
          error={screen.error}
          dest={dest}
          onDestChange={setDest}
          selected={selected}
          onSelectedChange={setSelected}
          onExtract={() => extract(screen.info)}
          onClose={() => setScreen({ kind: "home" })}
          encoding={encoding}
          onEncodingChange={(enc) => openPath(screen.info.path, enc)}
        />
        {screen.bombWarning && (
          <BombDialog
            warning={screen.bombWarning}
            onProceed={() => extract(screen.info, true)}
            onCancel={() => setScreen({ kind: "archive", info: screen.info })}
          />
        )}
        </>
      );
    case "progress": {
      const q = screen.question;
      return (
        <>
          <ProgressView name={screen.info.name} progress={screen.progress} cancelling={screen.cancelling} onCancel={cancel} />
          {q?.kind === "password" && (
            <PasswordDialog key={`${q.name}:${q.wrong}`} name={q.name} wrong={q.wrong} onSubmit={(password) => reply({ kind: "password", password })} />
          )}
          {q?.kind === "conflict" && (
            <ConflictDialog key={q.name} name={q.name} onAnswer={(action, applyToAll) => reply({ kind: "conflict", action, applyToAll })} onCancel={cancel} />
          )}
        </>
      );
    }
    case "done":
      return <Done report={screen.report} onBack={() => setScreen({ kind: "archive", info: screen.info })} onHome={() => setScreen({ kind: "home" })} />;
  }
}
