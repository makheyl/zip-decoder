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
  /** The archive's index was damaged; entries were found by scanning the file. */
  recovered: boolean;
  /** Number of files a split archive is made of (1 if not split). */
  parts: number;
  /** "ZIP", "7z", "RAR", "TAR + gzip", ... */
  format: string;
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
  /** Saved under another name (not allowed on this system); `reason` is the new path. */
  renamed: Issue[];
  cancelled: boolean;
  bytes: number;
  dest: string;
  /** Set when nothing was extracted because it looks like a zip bomb. */
  bombWarning: string | null;
}

/** `encoding`: WHATWG label for non-UTF-8 names, or null for the ZIP default (CP437).
 *  `password`: for 7z/RAR archives whose file list is encrypted. */
export const openArchive = (path: string, encoding: string | null = null, password: string | null = null) =>
  invoke<ArchiveInfo>("open_archive", { path, encoding, password });

/** Errors from `openArchive` that mean "ask for the password and try again". */
export const PASSWORD_ERRORS = ["A password is required", "Wrong password"];

/** Filename encodings offered for archives made on non-UTF-8 systems. */
export const ENCODINGS: { label: string | null; name: string }[] = [
  { label: null, name: "Automatic (UTF-8 / DOS)" },
  { label: "shift_jis", name: "Japanese (Shift_JIS)" },
  { label: "gbk", name: "Chinese Simplified (GBK)" },
  { label: "big5", name: "Chinese Traditional (Big5)" },
  { label: "euc-kr", name: "Korean (EUC-KR)" },
  { label: "windows-1251", name: "Cyrillic (Windows-1251)" },
  { label: "ibm866", name: "Cyrillic DOS (CP866)" },
  { label: "windows-1252", name: "Western (Windows-1252)" },
  { label: "windows-1250", name: "Central European (Windows-1250)" },
  { label: "windows-1253", name: "Greek (Windows-1253)" },
  { label: "windows-1254", name: "Turkish (Windows-1254)" },
  { label: "windows-874", name: "Thai (Windows-874)" },
];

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
export function extract(dest: string, selection: number[] | null, allowBomb: boolean, onEvent: (e: JobEvent) => void) {
  const channel = new Channel<JobEvent>();
  channel.onmessage = onEvent;
  return invoke<ReportMsg>("extract", { dest, selection, allowBomb, onEvent: channel });
}

/** Decompress and check every entry without writing anything. */
export function testArchive(onEvent: (e: JobEvent) => void) {
  const channel = new Channel<JobEvent>();
  channel.onmessage = onEvent;
  return invoke<ReportMsg>("test_archive", { onEvent: channel });
}

/** The first `maxBytes` of an entry. */
export const preview = (index: number, maxBytes: number) => invoke<ArrayBuffer>("preview", { index, maxBytes, password: null });

export interface RecoverProgressMsg {
  tried: number;
  /** Total candidates when known; null for a custom wordlist or a huge keyspace. */
  total: number | null;
  current: string;
  elapsedMs: number;
}

export interface RecoverResult {
  /** The password, if one was found. */
  found: string | null;
  cancelled: boolean;
}

/** Character sets offered for brute force. */
export const CHARSETS = {
  digits: "0123456789",
  lower: "abcdefghijklmnopqrstuvwxyz",
  upper: "ABCDEFGHIJKLMNOPQRSTUVWXYZ",
  symbols: "!@#$%^&*()-_=+[]{};:,.?",
} as const;

/** Try to recover the password of the archive at `path`. Progress arrives via `onProgress`;
 *  stop it with `cancel()`. */
export function recoverPassword(
  path: string,
  encoding: string | null,
  wordlist: string | null,
  charset: string,
  minLen: number,
  maxLen: number,
  onProgress: (p: RecoverProgressMsg) => void,
) {
  const channel = new Channel<RecoverProgressMsg>();
  channel.onmessage = onProgress;
  return invoke<RecoverResult>("recover_password", { path, encoding, wordlist, charset, minLen, maxLen, onProgress: channel });
}

/** How many candidates a search would try, or null if too many to count ahead of time. */
export const recoverEstimate = (charset: string, minLen: number, maxLen: number, hasWordlist: boolean) =>
  invoke<number | null>("recover_estimate", { charset, minLen, maxLen, hasWordlist });

export const logDir = () => invoke<string>("log_dir");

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

/** Show the system's open-file dialog for an archive; null if cancelled. */
export async function pickArchive(): Promise<string | null> {
  const { open } = await import("@tauri-apps/plugin-dialog");
  const path = await open({ multiple: false, directory: false, filters: [{ name: "Archives", extensions: ["zip", "7z", "rar", "tar", "gz", "tgz", "bz2", "tbz2", "xz", "txz", "zst", "tzst", "jar", "apk", "z01", "001"] }, { name: "All files", extensions: ["*"] }] });
  return typeof path === "string" ? path : null;
}
