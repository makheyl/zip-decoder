// Small preferences kept in the webview's localStorage (persists across app restarts).

export interface Recent {
  path: string;
  name: string;
}

const RECENTS = "recentArchives";
const MAX_RECENTS = 8;

export function loadRecents(): Recent[] {
  try {
    const v = JSON.parse(localStorage.getItem(RECENTS) ?? "[]");
    return Array.isArray(v) ? v.filter((r) => typeof r?.path === "string" && typeof r?.name === "string") : [];
  } catch {
    return [];
  }
}

/** Put `r` first, drop duplicates, keep the newest few. */
export function addRecent(r: Recent): Recent[] {
  const list = [r, ...loadRecents().filter((x) => x.path !== r.path)].slice(0, MAX_RECENTS);
  localStorage.setItem(RECENTS, JSON.stringify(list));
  return list;
}

export function clearRecents(): Recent[] {
  localStorage.removeItem(RECENTS);
  return [];
}

export type Theme = "system" | "light" | "dark";
const THEME = "theme";

export function loadTheme(): Theme {
  const t = localStorage.getItem(THEME);
  return t === "light" || t === "dark" ? t : "system";
}

export function applyTheme(t: Theme) {
  if (t === "system") {
    localStorage.removeItem(THEME);
    delete document.documentElement.dataset.theme;
  } else {
    localStorage.setItem(THEME, t);
    document.documentElement.dataset.theme = t;
  }
}
