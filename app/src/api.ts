import { Channel, invoke } from "@tauri-apps/api/core";

/** [name, size, compressed, method, encrypted, isDir, modified] — see EntryRow in src-tauri/src/lib.rs */
export type EntryRow = [string, number, number, string, boolean, boolean, string | null];

export interface ArchiveInfo {
  path: string;
  name: string;
  defaultDest: string;
  archiveSize: number;
  totalSize: number;
  compressedSize: number;
  fileCount: number;
  encryptedCount: number;
  comment: string;
  entries: EntryRow[];
}

export interface ProgressMsg {
  bytesDone: number;
  bytesTotal: number;
  entriesDone: number;
  entriesTotal: number;
  current: string;
  elapsedMs: number;
}

export interface Issue {
  name: string;
  reason: string;
}

export interface ReportMsg {
  ok: number;
  skipped: Issue[];
  failed: Issue[];
  cancelled: boolean;
  bytes: number;
  dest: string;
}

export const openArchive = (path: string) => invoke<ArchiveInfo>("open_archive", { path });

export type JobEvent =
  | ({ kind: "progress" } & ProgressMsg)
  | { kind: "askConflict"; name: string }
  | { kind: "askPassword"; name: string; wrong: boolean };

export type ConflictAction = "overwrite" | "skip" | "rename";

export type Answer =
  | { kind: "conflict"; action: ConflictAction; applyToAll: boolean }
  | { kind: "password"; password: string | null }
  | { kind: "cancel" };

/** `selection`: entry indices, or null for everything. */
export function extract(dest: string, selection: number[] | null, onEvent: (e: JobEvent) => void) {
  const channel = new Channel<JobEvent>();
  channel.onmessage = onEvent;
  return invoke<ReportMsg>("extract", { dest, selection, onEvent: channel });
}

export const answer = (answer: Answer) => invoke<void>("answer", { answer });

export const initialPath = () => invoke<string | null>("initial_path");

export const cancel = () => invoke<void>("cancel");

/** Errors from commands arrive as plain strings; anything else is unexpected. */
export const errorText = (e: unknown) => (typeof e === "string" ? e : "Something went wrong. Please try again.");

export function formatBytes(n: number): string {
  if (n < 1024) return `${n} B`;
  const units = ["KB", "MB", "GB", "TB"];
  let v = n;
  let i = -1;
  do {
    v /= 1024;
    i++;
  } while (v >= 1024 && i < units.length - 1);
  return `${v.toFixed(v < 10 ? 1 : 0)} ${units[i]}`;
}
