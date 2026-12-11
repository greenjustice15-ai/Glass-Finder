// Keyboard shortcuts as text ("Ctrl+Shift+F"), the form filters and
// bookmarks store (Filters.csv, Bookmarks.csv) and menus show.

export interface KeyLike {
  key: string;
  ctrlKey: boolean;
  shiftKey: boolean;
  altKey: boolean;
  metaKey: boolean;
  /** The physical key (`Digit1`, `KeyF`): with Shift, `key` is `!` for 1. */
  code?: string | undefined;
}

/** Normalises a key name: letters upper case, named keys as written here. */
function keyName(key: string): string {
  if (key === "+") return "Plus";
  if (key.length === 1) return key === " " ? "Space" : key.toUpperCase();
  const named: Record<string, string> = {
    arrowup: "Up",
    arrowdown: "Down",
    arrowleft: "Left",
    arrowright: "Right",
    escape: "Esc",
    " ": "Space",
    "+": "Plus",
  };
  return named[key.toLowerCase()] ?? key[0]!.toUpperCase() + key.slice(1);
}

/** The text of a key event ("Ctrl+Shift+F"); empty for a lone modifier. */
export function shortcutOf(e: KeyLike): string {
  if (["Control", "Shift", "Alt", "Meta"].includes(e.key)) return "";
  const parts: string[] = [];
  if (e.ctrlKey || e.metaKey) parts.push("Ctrl");
  if (e.altKey) parts.push("Alt");
  if (e.shiftKey) parts.push("Shift");
  const physical = /^(?:Digit|Key)([0-9A-Z])$/.exec(e.code ?? "");
  parts.push(physical ? physical[1]! : keyName(e.key));
  return parts.join("+");
}

/** A stored shortcut in the canonical form `shortcutOf` gives; empty when
 * it cannot be read (Everything's numeric codes, for example). */
export function normalizeShortcut(text: string): string {
  const parts = text
    .split("+")
    .map((p) => p.trim())
    .filter((p) => p !== "");
  if (parts.length === 0) return "";
  const key = parts[parts.length - 1]!;
  if (/^\d+$/.test(text.trim()) && text.trim().length > 1) return "";
  const mods = new Set(parts.slice(0, -1).map((m) => m.toLowerCase()));
  const out: string[] = [];
  if (mods.has("ctrl") || mods.has("control")) out.push("Ctrl");
  if (mods.has("alt")) out.push("Alt");
  if (mods.has("shift")) out.push("Shift");
  out.push(keyName(key));
  return out.join("+");
}

/** True when the event is the stored shortcut. */
export function matches(e: KeyLike, shortcut: string): boolean {
  const s = normalizeShortcut(shortcut);
  return s !== "" && s === shortcutOf(e);
}
