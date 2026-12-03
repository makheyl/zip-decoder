import { useState } from "react";
import { applyTheme, loadTheme, type Theme } from "../prefs";

const NEXT: Record<Theme, Theme> = { system: "light", light: "dark", dark: "system" };
const LABEL: Record<Theme, string> = { system: "◐ System", light: "☀ Light", dark: "☾ Dark" };

/** Cycles System → Light → Dark. */
export function ThemeToggle() {
  const [theme, setTheme] = useState(loadTheme);
  return (
    <button
      className="small"
      title="Theme"
      aria-label={`Theme: ${theme}. Click to change.`}
      onClick={() => {
        const t = NEXT[theme];
        applyTheme(t);
        setTheme(t);
      }}
    >
      {LABEL[theme]}
    </button>
  );
}
