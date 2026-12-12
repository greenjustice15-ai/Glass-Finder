import { useEffect, useRef, useState } from "react";
import { normalizeShortcut } from "../keys";
import { api } from "../api";
import { bindings } from "../keymap";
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

const OPTION_COMMANDS: Partial<Record<(typeof OPTION_KEYS)[number], string>> = {
  matchCase: "search.matchCase",
  matchWholeWord: "search.matchWholeWord",
  matchPath: "search.matchPath",
  matchDiacritics: "search.matchDiacritics",
  regex: "search.regex",
};

const SORTS: [string, string][] = [
  ["name", "Name"],
  ["path", "Path"],
  ["size", "Size"],
  ["extension", "Extension"],
  ["type", "Type"],
  ["date-modified", "Date Modified"],
  ["date-created", "Date Created"],
  ["attributes", "Attributes"],
  ["date-recently-changed", "Date Recently Changed"],
  ["run-count", "Run Count"],
  ["date-run", "Date Run"],
];

function useMenus(): { name: string; items: Item[] }[] {
  const request = useUi((s) => s.request);
  const lists = useUi((s) => s.lists);
  const keymap = useUi((s) => s.keymap);
  useUi((s) => s.viewId);
  const b = bindings(keymap);
  // The first key of a command, as the menus show it.
  const k = (id: string | undefined) => (id ? b.get(id)?.[0] : undefined);
  const search: Item[] = [
    ...OPTION_KEYS.map((key) => ({
      label: OPTION_LABELS[key],
      keys: k(OPTION_COMMANDS[key]),
      checked: request[key],
      run: () => actions.toggleOption(key),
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
    { label: "Organize Filters...", keys: k("filters.organize"), run: () => actions.openDialog({ kind: "organizeFilters" }) },
  ];
  const bookmarks: Item[] = [
    { label: "Add to Bookmarks...", keys: k("bookmarks.add"), run: () => actions.openDialog({ kind: "addBookmark" }) },
    { label: "Organize Bookmarks...", keys: k("bookmarks.organize"), run: () => actions.openDialog({ kind: "organizeBookmarks" }) },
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
    { label: "Back", keys: k("history.back"), disabled: !nav.canBack(), run: () => actions.navigate("back") },
    { label: "Forward", keys: k("history.forward"), disabled: !nav.canForward(), run: () => actions.navigate("forward") },
    { label: "Home", keys: k("history.home"), run: () => actions.navigate("home") },
    SEP,
    { label: "Search Suggestions", keys: "Ctrl+Space", run: () => void actions.suggest(useUi.getState().request.text) },
    { label: "Show Search History...", keys: k("history.show"), run: () => actions.openDialog({ kind: "searchHistory" }) },
    { label: "Show Run History...", run: () => actions.openDialog({ kind: "runHistory" }) },
    SEP,
    { label: "History Options...", run: () => actions.openDialog({ kind: "options", page: "history" }) },
  ];
  const undoLabels = useUi((s) => s.undoLabels);
  const fileList = useUi((s) => s.status?.fileList ?? null);
  const file: Item[] = [
    { label: "Open File List...", keys: k("file.openList"), run: () => void actions.openFileList(null) },
    { label: "Close File List", disabled: !fileList, run: () => void actions.closeFileList() },
    { label: "File List Editor...", run: () => actions.openDialog({ kind: "fileListEditor" }) },
    SEP,
    { label: "Export...", keys: k("file.export"), run: () => void actions.exportResults(false) },
    { label: "Export Selection...", run: () => void actions.exportResults(true) },
    SEP,
    { label: "Exit", keys: k("file.exit"), run: () => void api.exitApp() },
  ];
  const edit: Item[] = [
    { label: undoLabels[0] ?? "Undo", keys: k("edit.undo"), disabled: undoLabels.length === 0, run: () => void actions.undo() },
    { label: "Undo History...", run: () => actions.openDialog({ kind: "undoHistory" }) },
    SEP,
    { label: "Cut", keys: k("list.cutFiles"), run: () => void actions.copyFiles(true) },
    { label: "Copy", keys: k("list.copyFiles"), run: () => void actions.copyFiles(false) },
    { label: "Paste", keys: k("list.paste"), run: () => void actions.pasteFiles() },
    { label: "Copy Full Path", keys: k("list.copyPath"), run: () => void actions.copyPath(actions.target()) },
    SEP,
    { label: "Rename...", keys: k("list.rename"), run: () => actions.startRename() },
    { label: "Advanced Rename...", run: () => actions.openDialog({ kind: "rename" }) },
    { label: "Copy To...", keys: k("list.copyTo"), run: () => void actions.transfer("copy") },
    { label: "Move To...", keys: k("list.moveTo"), run: () => void actions.transfer("move") },
    { label: "Delete", keys: k("list.delete"), run: () => void actions.deleteFiles(false) },
    { label: "Properties", keys: k("list.properties"), run: () => void actions.properties() },
    SEP,
    { label: "Select All", keys: k("list.selectAll"), run: () => actions.selectAll() },
    { label: "Invert Selection", keys: k("list.invertSelection"), run: () => actions.invertSelection() },
  ];
  const view: Item[] = [
    ...SORTS.map(([name, label]) => ({
      label: `Sort by ${label}`,
      keys: k(`sort.${name}`),
      checked: request.sort === name,
      run: () => actions.sortBy(name),
    })),
    SEP,
    { label: "Ascending", checked: !request.descending, run: () => request.descending && actions.sortBy(request.sort) },
    { label: "Descending", checked: request.descending, run: () => !request.descending && actions.sortBy(request.sort) },
    { label: "Mix Files and Folders", checked: request.sortMix, run: () => actions.setSortMix(!request.sortMix) },
    { label: "Clear Secondary Sort", disabled: request.secondarySort === "", run: () => actions.clearSecondarySort() },
    SEP,
    { label: "Columns...", run: () => actions.openDialog({ kind: "addColumns" }) },
    { label: "Size Columns to Fit", keys: k("columns.autoFit"), run: () => actions.autoFit(useUi.getState().columns.map((c) => c.name)) },
  ];
  const paused = useUi((s) => s.status?.paused ?? false);
  const index: Item[] = [
    { label: "Index Journal...", run: () => actions.openDialog({ kind: "indexJournal" }) },
    SEP,
    { label: "Pause Updates", checked: paused, run: () => void actions.setPaused(!paused) },
    { label: "Update Indexes", disabled: !paused, run: () => void api.updateIndexes() },
    SEP,
    { label: "Rescan All Now", run: () => void api.rescan(null) },
    { label: "Force Rebuild", run: () => void api.rebuildIndex() },
    SEP,
    { label: "Index Options...", run: () => actions.openDialog({ kind: "options", page: "indexes" }) },
  ];
  const tools: Item[] = [
    { label: "Keyboard Shortcuts...", keys: k("tools.keyboard"), run: () => actions.openDialog({ kind: "keyboard" }) },
    SEP,
    { label: "Options...", keys: k("tools.options"), run: () => actions.openDialog({ kind: "options" }) },
  ];
  return [
    { name: "File", items: file },
    { name: "Edit", items: edit },
    { name: "View", items: view },
    { name: "Search", items: search },
    { name: "Bookmarks", items: bookmarks },
    { name: "History", items: history },
    { name: "Index", items: index },
    { name: "Tools", items: tools },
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
