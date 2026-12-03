import { useEffect, useRef, useState } from "react";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import * as api from "./api";
import type { ArchiveInfo, JobEvent, ProgressMsg, ReportMsg } from "./api";
import { addRecent, applyTheme, loadRecents, loadTheme } from "./prefs";
import { Home } from "./screens/Home";
import { ArchiveView } from "./screens/ArchiveView";
import { ProgressView } from "./screens/ProgressView";
import { Done } from "./screens/Done";
import { PasswordDialog } from "./components/PasswordDialog";
import { ConflictDialog } from "./components/ConflictDialog";
import { BombDialog } from "./components/BombDialog";
import { RecoverDialog } from "./components/RecoverDialog";
import "./App.css";

applyTheme(loadTheme());

/** A question the running job is waiting on. */
type Question = { kind: "conflict"; name: string } | { kind: "password"; name: string; wrong: boolean };

export type JobMode = "extract" | "test";

type Screen =
  | { kind: "home"; error?: string; askPassword?: { path: string; enc: string | null; wrong: boolean } }
  | { kind: "archive"; info: ArchiveInfo; error?: string; bombWarning?: string }
  | { kind: "progress"; mode: JobMode; info: ArchiveInfo; progress?: ProgressMsg; question?: Question; cancelling: boolean }
  | { kind: "done"; mode: JobMode; info: ArchiveInfo; report: ReportMsg };

export default function App() {
  const [screen, setScreen] = useState<Screen>({ kind: "home" });
  const [opening, setOpening] = useState(false);
  const [recents, setRecents] = useState(loadRecents);
  // Per-archive choices; kept while moving between the archive, progress and results screens.
  const [dest, setDest] = useState("");
  const [selected, setSelected] = useState<Set<number>>(() => new Set());
  const [encoding, setEncoding] = useState<string | null>(null);
  const screenRef = useRef(screen);
  screenRef.current = screen;
  // Password given to open the current archive (7z/RAR with an encrypted file list).
  const openPassword = useRef<{ path: string; password: string } | null>(null);
  // The archive whose password is being recovered, if the recovery dialog is open.
  const [recovering, setRecovering] = useState<{ path: string; enc: string | null } | null>(null);

  /** Open an archive. Re-opening the same one with another `enc` keeps the destination and selection. */
  const openPath = async (path: string, enc: string | null = null, password?: string) => {
    if (screenRef.current.kind === "progress") return;
    const current = screenRef.current;
    const reopening = current.kind === "archive" && current.info.path === path;
    setOpening(true);
    try {
      const pw = password ?? (openPassword.current?.path === path ? openPassword.current.password : null);
      const info = await api.openArchive(path, enc, pw);
      openPassword.current = pw ? { path, password: pw } : null;
      setEncoding(enc);
      if (!reopening) {
        setDest(info.defaultDest);
        setSelected(new Set());
      }
      setRecents(addRecent({ path: info.path, name: info.name }));
      setScreen({ kind: "archive", info });
    } catch (e) {
      const text = api.errorText(e);
      if (api.PASSWORD_ERRORS.includes(text)) {
        setScreen({ kind: "home", askPassword: { path, enc, wrong: password !== undefined } });
      } else {
        setScreen({ kind: "home", error: text });
      }
    } finally {
      setOpening(false);
    }
  };

  const pickAndOpen = async () => {
    const path = await api.pickArchive();
    if (path) openPath(path);
  };

  const updateProgress = (patch: Partial<Extract<Screen, { kind: "progress" }>>) =>
    setScreen((s) => (s.kind === "progress" ? { ...s, ...patch } : s));

  const onJobEvent = (e: JobEvent) => {
    if (e.kind === "progress") updateProgress({ progress: e });
    else if (e.kind === "askConflict") updateProgress({ question: { kind: "conflict", name: e.name } });
    else updateProgress({ question: { kind: "password", name: e.name, wrong: e.wrong } });
  };

  const runJob = async (mode: JobMode, info: ArchiveInfo, allowBomb = false) => {
    setScreen({ kind: "progress", mode, info, cancelling: false });
    const selection = selected.size > 0 ? [...selected].sort((a, b) => a - b) : null;
    try {
      const report = mode === "test" ? await api.testArchive(onJobEvent) : await api.extract(dest, selection, allowBomb, onJobEvent);
      if (report.bombWarning) setScreen({ kind: "archive", info, bombWarning: report.bombWarning });
      else setScreen({ kind: "done", mode, info, report });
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

  // Keyboard shortcuts. The handler is installed once and reads the latest state through a ref.
  const shortcuts = useRef<(e: KeyboardEvent) => void>(() => {});
  shortcuts.current = (e) => {
    const s = screenRef.current;
    const mod = e.ctrlKey || e.metaKey;
    const key = e.key.toLowerCase();
    if (document.querySelector("dialog[open]")) return; // dialogs handle their own keys
    if (mod && key === "o" && s.kind !== "progress") {
      e.preventDefault();
      pickAndOpen();
    } else if (mod && key === "e" && s.kind === "archive") {
      e.preventDefault();
      runJob("extract", s.info);
    } else if (mod && key === "f" && s.kind === "archive") {
      e.preventDefault();
      document.getElementById("filter")?.focus();
    } else if (key === "escape" && s.kind === "progress" && !s.cancelling) {
      e.preventDefault();
      cancel();
    }
  };

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => shortcuts.current(e);
    window.addEventListener("keydown", onKey);
    // Drag and drop anywhere in the window, plus an archive given on the command line.
    api.initialPath().then((p) => {
      if (p) openPath(p);
    });
    const unlisten = getCurrentWebview().onDragDropEvent((e) => {
      if (e.payload.type === "drop" && e.payload.paths.length > 0) openPath(e.payload.paths[0]);
    });
    return () => {
      window.removeEventListener("keydown", onKey);
      unlisten.then((f) => f());
    };
  }, []);

  const screenEl = (() => {
    switch (screen.kind) {
      case "home":
        return (
          <>
            <Home onPick={pickAndOpen} onOpen={(p) => openPath(p)} busy={opening} error={screen.error} recents={recents} onRecentsChange={setRecents} />
            {screen.askPassword && (
              <PasswordDialog
                key={String(screen.askPassword.wrong)}
                name={screen.askPassword.path.split(/[\\/]/).pop() ?? ""}
                wrong={screen.askPassword.wrong}
                skipLabel="Cancel"
                onRecover={() => setRecovering({ path: screen.askPassword!.path, enc: screen.askPassword!.enc })}
                onSubmit={(pw) => {
                  const ask = screen.askPassword!;
                  if (pw === null) setScreen({ kind: "home" });
                  else openPath(ask.path, ask.enc, pw);
                }}
              />
            )}
          </>
        );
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
              onExtract={() => runJob("extract", screen.info)}
              onTest={() => runJob("test", screen.info)}
              onRecover={screen.info.encryptedCount > 0 ? () => setRecovering({ path: screen.info.path, enc: encoding }) : undefined}
              onClose={() => setScreen({ kind: "home" })}
              encoding={encoding}
              onEncodingChange={(enc) => openPath(screen.info.path, enc)}
            />
            {screen.bombWarning && (
              <BombDialog
                warning={screen.bombWarning}
                onProceed={() => runJob("extract", screen.info, true)}
                onCancel={() => setScreen({ kind: "archive", info: screen.info })}
              />
            )}
          </>
        );
      case "progress": {
        const q = screen.question;
        const title = `${screen.mode === "test" ? "Testing" : "Extracting"} ${screen.info.name}`;
        return (
          <>
            <ProgressView title={title} progress={screen.progress} cancelling={screen.cancelling} onCancel={cancel} />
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
        return (
          <Done
            mode={screen.mode}
            report={screen.report}
            onBack={() => setScreen({ kind: "archive", info: screen.info })}
            onHome={() => setScreen({ kind: "home" })}
          />
        );
    }
  })();

  return (
    <>
      {screenEl}
      {recovering && (
        <RecoverDialog
          path={recovering.path}
          encoding={recovering.enc}
          onClose={() => setRecovering(null)}
          onUse={(password) => {
            const path = recovering.path;
            const enc = recovering.enc;
            setRecovering(null);
            openPath(path, enc, password);
          }}
        />
      )}
    </>
  );
}
