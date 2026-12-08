import { useEffect, useRef } from "react";
import { api, events } from "./api";
import { ContextMenu } from "./components/ContextMenu";
import { ResultsList, ROW_HEIGHT } from "./components/ResultsList";
import { SearchBar } from "./components/SearchBar";
import { StatusBar } from "./components/StatusBar";
import { actions, applyReply, type OptionKey, useUi } from "./store";
import { pageRows } from "./virtual";
import { runBenchmark } from "./benchmark";

let benchmarkStarted = false;

const TOGGLES: Record<string, OptionKey> = {
  i: "matchCase",
  b: "matchWholeWord",
  u: "matchPath",
  m: "matchDiacritics",
};

/** Keyboard handling for the whole window, Everything-style. */
function onKeyDown(e: KeyboardEvent, input: HTMLInputElement | null): void {
  const s = useUi.getState();
  const ctrl = e.ctrlKey || e.metaKey;
  const page = pageRows(ROW_HEIGHT, Math.max(ROW_HEIGHT, window.innerHeight - 90));
  const move = (row: number) => {
    e.preventDefault();
    actions.select(row);
  };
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
      void actions.open(actions.target(), ctrl);
      return;
    case "Escape":
      e.preventDefault();
      if (s.menu) actions.openMenu(null);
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
    actions.search();
    void api.uiReady();
    return () => {
      window.removeEventListener("keydown", keys);
      window.clearInterval(poll);
      for (const u of unlisten) void u.then((f) => f());
    };
  }, []);

  // Status-bar messages ("Copied …") fade after a few seconds.
  useEffect(() => {
    if (!message) return;
    const t = window.setTimeout(() => useUi.setState({ message: null }), 4000);
    return () => window.clearTimeout(t);
  }, [message]);

  return (
    <div className="flex h-full flex-col" onContextMenu={(e) => e.preventDefault()}>
      <SearchBar ref={input} />
      <ResultsList />
      <StatusBar />
      <ContextMenu />
    </div>
  );
}
