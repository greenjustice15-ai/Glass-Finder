// Editable keyboard shortcuts (M3.4, PARITY section 4): commands with
// Everything's default keys, each changeable; the changes are saved in the
// INI as `keyboard_shortcuts` ("command=Ctrl+X;F3|other=" , D-053).
// Movement keys (arrows, Page Up/Down, Home, End, Space, Enter, Escape) are
// fixed.

import { normalizeShortcut, shortcutOf, type KeyLike } from "./keys";

/** Where a shortcut works (Options > Keyboard). */
export type Scope = "global" | "search" | "list";

export interface Command {
  id: string;
  label: string;
  scope: Scope;
  keys: string[];
}

/** Every command with a shortcut, and Everything's default keys. */
export const COMMANDS: Command[] = [
  { id: "search.matchCase", label: "Search > Match Case", scope: "global", keys: ["Ctrl+I"] },
  { id: "search.matchWholeWord", label: "Search > Match Whole Word", scope: "global", keys: ["Ctrl+B"] },
  { id: "search.matchPath", label: "Search > Match Path", scope: "global", keys: ["Ctrl+U"] },
  { id: "search.matchDiacritics", label: "Search > Match Diacritics", scope: "global", keys: ["Ctrl+M"] },
  { id: "search.regex", label: "Search > Enable Regex", scope: "global", keys: ["Ctrl+R"] },
  { id: "search.focus", label: "Focus the search box", scope: "global", keys: ["F3", "Ctrl+F", "Alt+D"] },
  { id: "search.advanced", label: "Search > Advanced Search", scope: "global", keys: [] },
  { id: "filters.organize", label: "Search > Organize Filters", scope: "global", keys: ["Ctrl+Shift+F"] },
  { id: "bookmarks.add", label: "Bookmarks > Add to Bookmarks", scope: "global", keys: ["Ctrl+D"] },
  { id: "bookmarks.organize", label: "Bookmarks > Organize Bookmarks", scope: "global", keys: ["Ctrl+Shift+B"] },
  { id: "history.show", label: "History > Show Search History", scope: "global", keys: ["Ctrl+H"] },
  { id: "history.back", label: "History > Back", scope: "global", keys: ["Alt+Left"] },
  { id: "history.forward", label: "History > Forward", scope: "global", keys: ["Alt+Right"] },
  { id: "history.home", label: "History > Home", scope: "global", keys: ["Alt+Home"] },
  { id: "sort.name", label: "Sort by Name", scope: "global", keys: ["Ctrl+1"] },
  { id: "sort.path", label: "Sort by Path", scope: "global", keys: ["Ctrl+2"] },
  { id: "sort.size", label: "Sort by Size", scope: "global", keys: ["Ctrl+3"] },
  { id: "sort.extension", label: "Sort by Extension", scope: "global", keys: ["Ctrl+4"] },
  { id: "sort.type", label: "Sort by Type", scope: "global", keys: ["Ctrl+5"] },
  { id: "sort.date-modified", label: "Sort by Date Modified", scope: "global", keys: ["Ctrl+6"] },
  { id: "sort.date-created", label: "Sort by Date Created", scope: "global", keys: ["Ctrl+7"] },
  { id: "sort.attributes", label: "Sort by Attributes", scope: "global", keys: ["Ctrl+8"] },
  { id: "sort.date-recently-changed", label: "Sort by Date Recently Changed", scope: "global", keys: ["Ctrl+9"] },
  { id: "columns.autoFit", label: "Size Columns to Fit", scope: "global", keys: ["Ctrl+Plus", "Ctrl+="] },
  { id: "list.selectAll", label: "Edit > Select All", scope: "list", keys: ["Ctrl+A"] },
  { id: "list.invertSelection", label: "Edit > Invert Selection", scope: "list", keys: [] },
  { id: "list.copyPath", label: "Copy Full Path", scope: "list", keys: ["Ctrl+Shift+C"] },
  { id: "list.openPath", label: "Open Path", scope: "list", keys: ["Ctrl+Enter"] },
  { id: "list.copyFiles", label: "Edit > Copy", scope: "list", keys: ["Ctrl+C", "Ctrl+Insert"] },
  { id: "list.cutFiles", label: "Edit > Cut", scope: "list", keys: ["Ctrl+X"] },
  { id: "list.paste", label: "Edit > Paste", scope: "list", keys: ["Ctrl+V", "Shift+Insert"] },
  { id: "list.delete", label: "Delete (Recycle Bin)", scope: "list", keys: ["Delete"] },
  { id: "list.deletePermanently", label: "Delete Permanently", scope: "list", keys: ["Shift+Delete"] },
  { id: "list.rename", label: "Rename", scope: "list", keys: ["F2"] },
  { id: "list.properties", label: "Properties", scope: "list", keys: ["Alt+Enter"] },
  { id: "list.contextMenu", label: "Context Menu", scope: "list", keys: ["Shift+F10", "ContextMenu"] },
  { id: "list.copyTo", label: "Edit > Copy To...", scope: "list", keys: [] },
  { id: "list.moveTo", label: "Edit > Move To...", scope: "list", keys: [] },
  { id: "edit.undo", label: "Edit > Undo", scope: "list", keys: ["Ctrl+Z"] },
  { id: "file.openList", label: "File > Open File List...", scope: "global", keys: ["Ctrl+O"] },
  { id: "file.export", label: "File > Export...", scope: "global", keys: ["Ctrl+S"] },
  { id: "file.exit", label: "File > Exit", scope: "global", keys: ["Ctrl+Q"] },
  { id: "view.reload", label: "Reload", scope: "global", keys: ["F5"] },
  { id: "tools.keyboard", label: "Keyboard Shortcuts...", scope: "global", keys: [] },
  { id: "tools.options", label: "Tools > Options...", scope: "global", keys: ["Ctrl+P"] },
];

/** Changed shortcuts, by command id. */
export type Overrides = Record<string, string[]>;

export function parseOverrides(text: string | undefined): Overrides {
  const out: Overrides = {};
  if (!text) return out;
  for (const part of text.split("|")) {
    const eq = part.indexOf("=");
    if (eq < 0) continue;
    const id = part.slice(0, eq).trim();
    if (!COMMANDS.some((c) => c.id === id)) continue;
    out[id] = part
      .slice(eq + 1)
      .split(";")
      .map(normalizeShortcut)
      .filter((k) => k !== "");
  }
  return out;
}

export function formatOverrides(o: Overrides): string {
  return Object.entries(o)
    .map(([id, keys]) => `${id}=${keys.join(";")}`)
    .join("|");
}

/** The keys of every command with the changes applied. */
export function bindings(o: Overrides): Map<string, string[]> {
  return new Map(COMMANDS.map((c) => [c.id, (o[c.id] ?? c.keys).map(normalizeShortcut)]));
}

/** The command a key event runs in `scope`; global commands work in both
 * the search box and the list. */
export function commandFor(e: KeyLike, scope: "search" | "list", o: Overrides): string | null {
  const key = shortcutOf(e);
  if (key === "") return null;
  const b = bindings(o);
  for (const c of COMMANDS) {
    if (c.scope !== "global" && c.scope !== scope) continue;
    if (b.get(c.id)?.includes(key)) return c.id;
  }
  return null;
}

/** The commands that already use `key` (to warn before assigning it). */
export function usersOf(key: string, o: Overrides): string[] {
  const k = normalizeShortcut(key);
  return [...bindings(o)].filter(([, keys]) => keys.includes(k)).map(([id]) => id);
}

/** Sets a command's keys; the defaults remove the override. */
export function setKeys(o: Overrides, id: string, keys: string[]): Overrides {
  const def = COMMANDS.find((c) => c.id === id)?.keys ?? [];
  const next = { ...o };
  const norm = keys.map(normalizeShortcut).filter((k) => k !== "");
  if (norm.join(";") === def.map(normalizeShortcut).join(";")) delete next[id];
  else next[id] = norm;
  return next;
}
