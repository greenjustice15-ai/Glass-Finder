import { useEffect, useRef } from "react";
import { api, events } from "./api";
import { ContextMenu } from "./components/ContextMenu";
import { ResultsList, ROW_HEIGHT } from "./components/ResultsList";
import { Dialogs } from "./components/Dialogs";
import { MenuBar } from "./components/MenuBar";
import { SearchBar } from "./components/SearchBar";
import { matches } from "./keys";
import { StatusBar } from "./components/StatusBar";
import { actions, applyReply, type OptionKey, type SelectMode, useUi } from "./store";
import { pageRows } from "./virtual";
import { runBenchmark } from "./benchmark";

let benchmarkStarted = false;

const TOGGLES: Record<string, OptionKey> = {
  i: "matchCase",
  b: "matchWholeWord",
  u: "matchPath",
  m: "matchDiacritics",
  r: "regex",
};

/** Window shortcuts of M3.3 (Ctrl+Shift+F, Ctrl+D, ...), and the filters' and
 * bookmarks' own shortcuts. True when the key was handled. */
function listKeys(e: KeyboardEvent): boolean {
  const ctrl = e.ctrlKey || e.metaKey;
  const key = e.key.toLowerCase();
  const run = (f: () => void) => {
    e.preventDefault();
    f();
    return true;
  };
  if (ctrl && e.shiftKey && key === "f") return run(() => actions.openDialog({ kind: "organizeFilters" }));
  if (ctrl && e.shiftKey && key === "b") return run(() => actions.openDialog({ kind: "organizeBookmarks" }));
  if (ctrl && !e.shiftKey && key === "d") return run(() => actions.openDialog({ kind: "addBookmark" }));
  if (ctrl && key === "h") return run(() => actions.openDialog({ kind: "searchHistory" }));
  if (e.altKey && e.key === "ArrowLeft") return run(() => actions.navigate("back"));
  if (e.altKey && e.key === "ArrowRight") return run(() => actions.navigate("forward"));
  if (e.altKey && e.key === "Home") return run(() => actions.navigate("home"));
  const { filters, bookmarks } = useUi.getState().lists;
  const f = filters.find((x) => matches(e, x.key));
  if (f) return run(() => actions.setFilter(f.name));
  const b = bookmarks.find((x) => matches(e, x.key));
  if (b) return run(() => actions.openBookmark(b));
  return false;
}

/** Keyboard handling for the whole window, Everything-style. */
function onKeyDown(e: KeyboardEvent, input: HTMLInputElement | null): void {
  const s = useUi.getState();
  if (s.dialog) return;
  if (listKeys(e)) return;
  const ctrl = e.ctrlKey || e.metaKey;
  const page = pageRows(ROW_HEIGHT, Math.max(ROW_HEIGHT, window.innerHeight - 90));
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
  if (ctrl && !e.shiftKey && !e.altKey && /^[1-9]$/.test(e.key)) {
    e.preventDefault();
    actions.sortByShortcut(Number(e.key));
    return;
  }
  if (ctrl && (e.key === "+" || e.key === "=" || e.code === "NumpadAdd")) {
    e.preventDefault();
    actions.autoFit(s.columns.map((c) => c.name));
    return;
  }
  if (ctrl && !e.shiftKey && e.key.toLowerCase() === "a" && inList) {
    e.preventDefault();
    actions.selectAll();
    return;
  }
  if (e.key === "F3" || (ctrl && !e.shiftKey && e.key.toLowerCase() === "f") || (e.altKey && e.key.toLowerCase() === "d")) {
    e.preventDefault();
    input?.focus();
    input?.select();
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
      else void actions.open(actions.target(), ctrl);
      return;
    case "Escape":
      e.preventDefault();
      if (s.menu) actions.openMenu(null);
      else if (s.suggestions) actions.closeSuggestions();
      else if (s.request.text !== "") actions.setText("");
      else void api.hideWindow();
      return;
  }
  if (ctrl && e.shiftKey && e.key.toLowerCase() === "c") {
    e.preventDefault();
    void actions.copyPath(actions.target());
    return;
  }
  const toggle = TOGGLES[e.key.toLowerCase()];
  if (ctrl && !e.shiftKey && !e.altKey && toggle) {
    e.preventDefault();
    actions.toggleOption(toggle);
  }
}

export function App() {
  const input = useRef<HTMLInputElement>(null);
  const message = useUi((s) => s.message);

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
