// The look settings of the Options dialog (M3.6, OPTS-002, OPTS-006,
// OPTS-008): theme, accent colour, result font size and the UI scale.

/** The result list's row height for a font size (22 px at the default 13). */
export function rowHeightFor(fontSize: number): number {
  return Math.max(22, Math.round(fontSize * 1.7));
}

let currentRowHeight = 22;
let currentZoom = 1;

/** The result list's row height now. */
export function rowHeight(): number {
  return currentRowHeight;
}

/** The UI scale now (1 = 100%). */
export function zoom(): number {
  return currentZoom;
}

/** `#rgb` or `#rrggbb`, or nothing. */
export function accentOf(text: string | undefined): string | null {
  const t = (text ?? "").trim();
  return /^#([0-9a-f]{3}|[0-9a-f]{6})$/i.test(t) ? t : null;
}

/** Whether the dark theme applies: `theme` 1 = dark, 2 = light, else the
 * system's choice. */
export function isDark(theme: string | undefined, systemDark: boolean): boolean {
  return theme === "1" ? true : theme === "2" ? false : systemDark;
}

/** Applies the look settings to the page; returns the UI scale. */
export function applyAppearance(settings: Record<string, string>): number {
  const root = document.documentElement;
  const systemDark = window.matchMedia?.("(prefers-color-scheme: dark)").matches ?? false;
  const dark = isDark(settings["theme"], systemDark);
  root.classList.toggle("dark", dark);
  root.style.colorScheme = dark ? "dark" : "light";
  const accent = accentOf(settings["accent_color"]);
  if (accent) root.style.setProperty("--gf-accent", accent);
  else root.style.removeProperty("--gf-accent");
  const size = Math.min(32, Math.max(9, Number(settings["font_size"] ?? 13) || 13));
  root.style.setProperty("--gf-row-font", `${size}px`);
  currentRowHeight = rowHeightFor(size);
  currentZoom = Math.min(2, Math.max(0.75, (Number(settings["scale"] ?? 100) || 100) / 100));
  return currentZoom;
}
