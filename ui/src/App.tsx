import { useEffect, useRef } from "react";
import { api, events } from "./api";
import { ContextMenu } from "./components/ContextMenu";
import { ResultsList } from "./components/ResultsList";
import { rowHeight } from "./appearance";
import { Dialogs } from "./components/Dialogs";
import { MenuBar } from "./components/MenuBar";
import { SearchBar } from "./components/SearchBar";
import { matches } from "./keys";
import { commandFor } from "./keymap";
import { StatusBar } from "./components/StatusBar";
import { actions, applyReply, type OptionKey, type SelectMode, useUi } from "./store";
import { pageRows } from "./virtual";
import { runBenchmark } from "./benchmark";

let benchmarkStarted = false;

/** Runs a command of the keymap (keymap.ts). */
function runCommand(id: string, input: HTMLInputElement | null): void {
  const s = useUi.getState();
  const option: Record<string, OptionKey> = {
    "search.matchCase": "matchCase",
    "search.matchWholeWord": "matchWholeWord",
    "search.matchPath": "matchPath",
    "search.matchDiacritics": "matchDiacritics",
    "search.regex": "regex",
  };
  if (option[id]) return actions.toggleOption(option[id]);
  if (id.startsWith("sort.")) return actions.sortBy(id.slice(5));
  switch (id) {
    case "search.focus":
      input?.focus();
      input?.select();
      return;
    case "search.advanced":
      return actions.openDialog({ kind: "advancedSearch" });
    case "filters.organize":
      return actions.openDialog({ kind: "organizeFilters" });
    case "bookmarks.add":
      return actions.openDialog({ kind: "addBookmark" });
    case "bookmarks.organize":
      return actions.openDialog({ kind: "organizeBookmarks" });
    case "history.show":
      return actions.openDialog({ kind: "searchHistory" });
    case "history.back":
      return actions.navigate("back");
    case "history.forward":
      return actions.navigate("forward");
    case "history.home":
      return actions.navigate("home");
    case "columns.autoFit":
      return actions.autoFit(s.columns.map((c) => c.name));
    case "list.selectAll":
      return actions.selectAll();
    case "list.invertSelection":
      return actions.invertSelection();
    case "list.copyPath":
      return void actions.copyPath(actions.target());
    case "list.openPath":
      return void actions.openSelection(true);
    case "tools.options":
      return actions.openDialog({ kind: "options" });
    case "tools.keyboard":
      return actions.openDialog({ kind: "keyboard" });
    case "list.copyFiles":
      return void actions.copyFiles(false);
    case "list.cutFiles":
      return void actions.copyFiles(true);
    case "list.paste":
      return void actions.pasteFiles();
    case "list.delete":
      return void actions.deleteFiles(false);
    case "list.deletePermanently":
      return void actions.deleteFiles(true);
    case "list.rename":
      return actions.startRename();
    case "list.properties":
      return void actions.properties();
    case "list.contextMenu": {
      const row = actions.target();
      const el = document.querySelector(`[aria-rowindex="${row + 1}"]`)?.getBoundingClientRect();
      return void actions.shellMenu(row, el ? [el.left + 40, el.bottom] : null, false);
    }
    case "list.copyTo":
      return void actions.transfer("copy");
    case "list.moveTo":
      return void actions.transfer("move");
    case "edit.undo":
      return void actions.undo();
    case "file.exit":
      return void api.exitApp();
    case "file.openList":
      return void actions.openFileList(null);
    case "file.export":
      return void actions.exportResults(false);
    case "view.reload":
      return actions.search();
  }
}

/** The keymap's commands, then the filters' and bookmarks' own shortcuts.
 * True when the key was handled. */
function commandKeys(e: KeyboardEvent, input: HTMLInputElement | null): boolean {
  const run = (f: () => void) => {
    e.preventDefault();
    f();
    return true;
  };
  const scope = document.activeElement === input ? "search" : "list";
  const id = commandFor(e, scope, useUi.getState().keymap);
  if (id) return run(() => runCommand(id, input));
  const { filters, bookmarks } = useUi.getState().lists;
  const f = filters.find((x) => matches(e, x.key));
  if (f) return run(() => actions.setFilter(f.name));
  const b = bookmarks.find((x) => matches(e, x.key));
  if (b) return run(() => actions.openBookmark(b));
  return false;
}

/** Type-ahead in the list (SEL-003): letters typed within a second jump to
 * the next row whose name starts with them. */
const typeAhead = { text: "", at: 0 };

function typeAheadKey(e: KeyboardEvent): boolean {
  if (e.ctrlKey || e.metaKey || e.altKey || e.key.length !== 1 || e.key === " ") return false;
  const now = performance.now();
  const again = now - typeAhead.at < 1000;
  typeAhead.text = again ? typeAhead.text + e.key : e.key;
  typeAhead.at = now;
  e.preventDefault();
  const s = useUi.getState();
  // A repeated single letter cycles through the rows starting with it.
  const same = typeAhead.text.length > 1 && [...typeAhead.text].every((c) => c === typeAhead.text[0]);
  const prefix = same ? typeAhead.text[0]! : typeAhead.text;
  const from = Math.max(0, s.selected) + (prefix.length === 1 ? 1 : 0);
  void api.findRow(s.viewId, prefix, from).then((row) => {
    if (row !== null && useUi.getState().viewId === s.viewId) actions.select(row);
  });
  return true;
}

/** Keyboard handling for the whole window, Everything-style. */
function onKeyDown(e: KeyboardEvent, input: HTMLInputElement | null): void {
  const s = useUi.getState();
  if (s.dialog || s.renaming !== null) return;
  if (commandKeys(e, input)) return;
  const ctrl = e.ctrlKey || e.metaKey;
  const page = pageRows(rowHeight(), Math.max(rowHeight(), window.innerHeight - 90));
  const inList = document.activeElement !== input;
  // Shift extends, Ctrl moves the focus only, Ctrl+Shift extends and keeps
  // (KEY-015); in the search box the arrows always select one row.
  const mode: SelectMode = !inList && !e.shiftKey
    ? "single"
    : e.shiftKey
      ? ctrl
        ? "extendKeep"
        : "extend"
      : ctrl
        ? "focus"
        : "single";
  const move = (row: number) => {
    e.preventDefault();
    actions.select(row, true, mode);
  };
  if (inList && !e.altKey && (e.key === " " )) {
    e.preventDefault();
    actions.selectFocused(ctrl);
    return;
  }
  switch (e.key) {
    case "ArrowDown":
      return move(s.selected + 1);
    case "ArrowUp":
      return move(s.selected <= 0 ? 0 : s.selected - 1);
    case "PageDown":
      return move(Math.max(0, s.selected) + page);
    case "PageUp":
      return move(s.selected - page);
    case "Home":
      if (ctrl || document.activeElement !== input) move(0);
      return;
    case "End":
      if (ctrl || document.activeElement !== input) move(s.count - 1);
      return;
    case "Enter":
      e.preventDefault();
      // Enter in the search box selects the most-run result and moves to
      // the list (HIST-008); in the list it opens the selection.
      if (document.activeElement === input && !ctrl && !e.shiftKey) void actions.enterFromSearch();
      else void actions.openSelection(ctrl);
      return;
    case "Escape":
      e.preventDefault();
      if (s.menu) actions.openMenu(null);
      else if (s.suggestions) actions.closeSuggestions();
      else if (s.request.text !== "") actions.setText("");
      else void api.hideWindow();
      return;
  }
  if (inList) typeAheadKey(e);
}

export function App() {
  const input = useRef<HTMLInputElement>(null);
  const message = useUi((s) => s.message);
  const zoom = useUi((s) => s.zoom);

  // The UI scale (OPTS-002).
  useEffect(() => {
    void api.setZoom(zoom).catch(() => {});
  }, [zoom]);

  // Focus the search box when the window is activated (OPTS-004).
  useEffect(() => {
    const onFocus = () => {
      if (useUi.getState().settings["focus_search_on_activate"] !== "1" || useUi.getState().dialog) return;
      input.current?.focus();
      input.current?.select();
    };
    window.addEventListener("focus", onFocus);
    return () => window.removeEventListener("focus", onFocus);
  }, []);

  useEffect(() => {
    const unlisten = [
      events.onResultsChanged((r) => applyReply(r, false, null)),
      events.onIndexStatus((s) => actions.setStatus(s)),
      events.onFocusSearch(() => {
        input.current?.focus();
        input.current?.select();
      }),
    ];
    const keys = (e: KeyboardEvent) => onKeyDown(e, input.current);
    window.addEventListener("keydown", keys);
    // Status (memory) while idle; events carry it while indexing.
    const poll = window.setInterval(() => {
      void api.getStatus().then(actions.setStatus, () => {});
    }, 2000);
    void api.getStatus().then(actions.setStatus, () => {});
    void api.appInfo().then((info) => {
      actions.setInfo(info);
      if (info.benchmark && !benchmarkStarted) {
        benchmarkStarted = true;
        void runBenchmark().catch((e: unknown) => useUi.setState({ message: `Benchmark failed: ${String(e)}` }));
      }
    }, () => {});
    void actions.startup().then(() => actions.search());
    actions.search();
    void api.uiReady();
    // Mouse back and forward buttons (HIST-009).
    const mouse = (e: MouseEvent) => {
      if (e.button === 3 || e.button === 4) {
        e.preventDefault();
        actions.navigate(e.button === 3 ? "back" : "forward");
      }
    };
    window.addEventListener("mouseup", mouse);
    return () => {
      window.removeEventListener("keydown", keys);
      window.removeEventListener("mouseup", mouse);
      window.clearInterval(poll);
      for (const u of unlisten) void u.then((f) => f());
    };
  }, []);

  // "Search <column>..." puts the focus in the search box.
  const focusSearch = useUi((s) => s.focusSearch);
  useEffect(() => {
    if (focusSearch > 0) input.current?.focus();
  }, [focusSearch]);

  // Status-bar messages ("Copied …") fade after a few seconds.
  useEffect(() => {
    if (!message) return;
    const t = window.setTimeout(() => useUi.setState({ message: null }), 4000);
    return () => window.clearTimeout(t);
  }, [message]);

  return (
    <div className="flex h-full flex-col" onContextMenu={(e) => e.preventDefault()}>
      <MenuBar />
      <SearchBar ref={input} />
      <ResultsList />
      <StatusBar />
      <ContextMenu />
      <Dialogs />
    </div>
  );
}
