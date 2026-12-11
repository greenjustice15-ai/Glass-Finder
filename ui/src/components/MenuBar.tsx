import { useEffect, useRef, useState } from "react";
import { normalizeShortcut } from "../keys";
import { actions, nav, OPTION_KEYS, OPTION_LABELS, useUi } from "../store";

interface Item {
  label: string;
  keys?: string | undefined;
  checked?: boolean;
  disabled?: boolean;
  run?: () => void;
  /** A heading (bookmark folders) or a separator when the label is "-". */
  heading?: boolean;
}

const SEP: Item = { label: "-" };

const OPTION_KEYS_TEXT: Partial<Record<(typeof OPTION_KEYS)[number], string>> = {
  matchCase: "Ctrl+I",
  matchWholeWord: "Ctrl+B",
  matchPath: "Ctrl+U",
  matchDiacritics: "Ctrl+M",
  regex: "Ctrl+R",
};

function useMenus(): { name: string; items: Item[] }[] {
  const request = useUi((s) => s.request);
  const lists = useUi((s) => s.lists);
  useUi((s) => s.viewId);
  const search: Item[] = [
    ...OPTION_KEYS.map((k) => ({
      label: OPTION_LABELS[k],
      keys: OPTION_KEYS_TEXT[k],
      checked: request[k],
      run: () => actions.toggleOption(k),
    })),
    SEP,
    { label: "Advanced Search...", run: () => actions.openDialog({ kind: "advancedSearch" }) },
    SEP,
    ...lists.filters.map((f) => ({
      label: f.name,
      keys: normalizeShortcut(f.key),
      checked: f.search.trim() === "" ? request.filter === "" : request.filter === f.name,
      run: () => actions.setFilter(f.name),
    })),
    SEP,
    {
      label: "Add to Filters...",
      disabled: request.text.trim() === "",
      run: () => {
        const name = window.prompt("Filter name", request.text);
        if (name && name.trim() !== "") actions.addSearchAsFilter(name.trim());
      },
    },
    { label: "Organize Filters...", keys: "Ctrl+Shift+F", run: () => actions.openDialog({ kind: "organizeFilters" }) },
  ];
  const bookmarks: Item[] = [
    { label: "Add to Bookmarks...", keys: "Ctrl+D", run: () => actions.openDialog({ kind: "addBookmark" }) },
    { label: "Organize Bookmarks...", keys: "Ctrl+Shift+B", run: () => actions.openDialog({ kind: "organizeBookmarks" }) },
  ];
  const folders = new Map<string, typeof lists.bookmarks>();
  for (const b of lists.bookmarks) folders.set(b.folder, [...(folders.get(b.folder) ?? []), b]);
  if (lists.bookmarks.length > 0) bookmarks.push(SEP);
  for (const [folder, items] of folders) {
    if (folder !== "") bookmarks.push({ label: folder, heading: true });
    for (const b of items) {
      bookmarks.push({ label: folder !== "" ? `    ${b.name}` : b.name, keys: normalizeShortcut(b.key), run: () => actions.openBookmark(b) });
    }
  }
  const history: Item[] = [
    { label: "Back", keys: "Alt+Left", disabled: !nav.canBack(), run: () => actions.navigate("back") },
    { label: "Forward", keys: "Alt+Right", disabled: !nav.canForward(), run: () => actions.navigate("forward") },
    { label: "Home", keys: "Alt+Home", run: () => actions.navigate("home") },
    SEP,
    { label: "Search Suggestions", keys: "Ctrl+Space", run: () => void actions.suggest(useUi.getState().request.text) },
    { label: "Show Search History...", keys: "Ctrl+H", run: () => actions.openDialog({ kind: "searchHistory" }) },
    { label: "Show Run History...", run: () => actions.openDialog({ kind: "runHistory" }) },
    SEP,
    { label: "History Options...", run: () => actions.openDialog({ kind: "historyOptions" }) },
  ];
  return [
    { name: "Search", items: search },
    { name: "Bookmarks", items: bookmarks },
    { name: "History", items: history },
  ];
}

/** Everything's menu bar: Search, Bookmarks and History (the rest arrive
 * with their milestones). */
export function MenuBar() {
  const menus = useMenus();
  const [open, setOpen] = useState<number | null>(null);
  const ref = useRef<HTMLDivElement>(null);
  useEffect(() => {
    if (open === null) return;
    const close = (e: MouseEvent) => {
      if (!ref.current?.contains(e.target as Node)) setOpen(null);
    };
    const key = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        e.stopPropagation();
        setOpen(null);
      }
    };
    window.addEventListener("mousedown", close);
    window.addEventListener("keydown", key, true);
    return () => {
      window.removeEventListener("mousedown", close);
      window.removeEventListener("keydown", key, true);
    };
  }, [open]);
  return (
    <div ref={ref} role="menubar" className="flex h-6 shrink-0 items-stretch bg-neutral-100 text-[13px] text-neutral-800 dark:bg-neutral-800 dark:text-neutral-200">
      {menus.map((m, i) => (
        <div key={m.name} className="relative">
          <button
            type="button"
            role="menuitem"
            aria-haspopup="menu"
            aria-expanded={open === i}
            className={`h-full px-2 ${open === i ? "bg-blue-600 text-white" : "hover:bg-neutral-200 dark:hover:bg-neutral-700"}`}
            onMouseDown={(e) => {
              e.preventDefault();
              setOpen(open === i ? null : i);
            }}
            onMouseEnter={() => {
              if (open !== null) setOpen(i);
            }}
          >
            {m.name}
          </button>
          {open === i && (
            <div
              role="menu"
              className="absolute left-0 top-full z-30 max-h-[80vh] min-w-64 overflow-y-auto rounded-b border border-neutral-300 bg-white py-1 shadow-lg dark:border-neutral-600 dark:bg-neutral-800"
            >
              {m.items.map((it, j) =>
                it.label === "-" ? (
                  <div key={j} className="my-1 border-t border-neutral-200 dark:border-neutral-700" />
                ) : it.heading ? (
                  <div key={j} className="px-3 py-0.5 text-xs font-medium text-neutral-500">
                    {it.label}
                  </div>
                ) : (
                  <button
                    key={j}
                    type="button"
                    role={it.checked === undefined ? "menuitem" : "menuitemcheckbox"}
                    aria-checked={it.checked}
                    disabled={it.disabled}
                    className="flex w-full items-center gap-2 whitespace-pre px-3 py-0.5 text-left hover:bg-blue-600 hover:text-white disabled:opacity-40 disabled:hover:bg-transparent disabled:hover:text-inherit"
                    onClick={() => {
                      setOpen(null);
                      it.run?.();
                    }}
                  >
                    <span className="w-3">{it.checked ? "✓" : ""}</span>
                    <span className="flex-1">{it.label}</span>
                    <span className="opacity-60">{it.keys}</span>
                  </button>
                ),
              )}
            </div>
          )}
        </div>
      ))}
    </div>
  );
}
