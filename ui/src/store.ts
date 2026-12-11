// UI state (Zustand): the search request, the current view, the index
// status and the selection. Searches go to the shell on every keystroke; the
// shell cancels the one still running, and replies to older requests are
// dropped here. M3.3: filters, bookmarks, macros, search and run history,
// navigation history and the dialogs that edit them.

import { create } from "zustand";
import {
  api,
  type AppInfo,
  type Bookmark,
  type IndexStatus,
  type Lists,
  type MatchFlags,
  type SearchReply,
  type SearchRequest,
  type SortKey,
} from "./api";
import { NavHistory } from "./nav";
import { RowCache } from "./rowCache";

export type OptionKey =
  | "matchCase"
  | "matchWholeWord"
  | "matchPath"
  | "matchDiacritics"
  | "matchPrefix"
  | "matchSuffix"
  | "ignorePunctuation"
  | "ignoreWhitespace"
  | "regex";

export const OPTION_KEYS: OptionKey[] = [
  "matchCase",
  "matchWholeWord",
  "matchPath",
  "matchDiacritics",
  "matchPrefix",
  "matchSuffix",
  "ignorePunctuation",
  "ignoreWhitespace",
  "regex",
];

export interface MenuState {
  x: number;
  y: number;
  row: number;
}

/** Which dialog is open. */
export type Dialog =
  | { kind: "organizeFilters" }
  | { kind: "organizeBookmarks" }
  | { kind: "addBookmark" }
  | { kind: "searchHistory" }
  | { kind: "runHistory" }
  | { kind: "advancedSearch" }
  | { kind: "setRunCount"; row: number; count: number }
  | { kind: "historyOptions" };

export interface UiState {
  request: SearchRequest;
  viewId: number;
  count: number;
  lastReply: SearchReply | null;
  status: IndexStatus | null;
  info: AppInfo | null;
  /** Selected row, -1 for none. */
  selected: number;
  /** Bumped when a new view should start at the top. */
  scrollReset: number;
  /** Bumped when the selection should be scrolled into view. */
  reveal: number;
  /** Bumped when cached rows arrive. */
  rowsVersion: number;
  /** Keystroke to painted rows, of the last typed search. */
  latencyMs: number | null;
  /** The last 200 of those, for the median and p95. */
  latencies: number[];
  menu: MenuState | null;
  message: string | null;
  lists: Lists;
  settings: Record<string, string>;
  dialog: Dialog | null;
  /** Search history suggestions shown under the search box. */
  suggestions: string[] | null;
  /** Bumped when the list should take the keyboard focus. */
  focusList: number;
}

export const NO_FLAGS: MatchFlags = {
  matchCase: false,
  matchWholeWord: false,
  matchPath: false,
  matchDiacritics: false,
  matchPrefix: false,
  matchSuffix: false,
  ignorePunctuation: false,
  ignoreWhitespace: false,
  regex: false,
};

export const initialRequest: SearchRequest = {
  text: "",
  sort: "name",
  descending: false,
  ...NO_FLAGS,
  filter: "",
};

export const useUi = create<UiState>(() => ({
  request: initialRequest,
  viewId: 0,
  count: 0,
  lastReply: null,
  status: null,
  info: null,
  selected: -1,
  scrollReset: 0,
  reveal: 0,
  rowsVersion: 0,
  latencyMs: null,
  latencies: [],
  menu: null,
  message: null,
  lists: { filters: [], bookmarks: [], macros: [] },
  settings: {},
  dialog: null,
  suggestions: null,
  focusList: 0,
}));

export const rowCache = new RowCache(api.getRows, () =>
  useUi.setState((s) => ({ rowsVersion: s.rowsVersion + 1 })),
);

/** Keystroke time of the typed search whose rows are not painted yet. */
export const pendingLatency = { viewId: 0, t0: 0 };

let searchSeq = 0;

export function sameRequest(a: SearchRequest, b: SearchRequest): boolean {
  return (
    a.text === b.text &&
    a.sort === b.sort &&
    a.descending === b.descending &&
    a.filter === b.filter &&
    OPTION_KEYS.every((k) => a[k] === b[k])
  );
}

/** The match flags of a request. */
export function flagsOf(r: SearchRequest): MatchFlags {
  const f = { ...NO_FLAGS };
  for (const k of OPTION_KEYS) f[k] = r[k];
  return f;
}

export const nav = new NavHistory<SearchRequest>(sameRequest);
let navTimer: number | undefined;

/** Records the current request in the navigation history after a pause in
 * typing, or at once. */
function noteNav(now: boolean): void {
  window.clearTimeout(navTimer);
  const push = () => nav.push(useUi.getState().request);
  if (now) push();
  else navTimer = window.setTimeout(push, 800);
}

/** Makes a reply the current view if it is newer than the one shown. */
export function applyReply(reply: SearchReply, newSearch: boolean, t0: number | null): void {
  const s = useUi.getState();
  if (reply.cancelled || reply.viewId <= s.viewId) return;
  if (!sameRequest(reply.request, s.request)) return;
  rowCache.reset(reply.viewId, reply.count, !newSearch);
  if (t0 !== null) {
    pendingLatency.viewId = reply.viewId;
    pendingLatency.t0 = t0;
  }
  useUi.setState({
    viewId: reply.viewId,
    count: reply.count,
    lastReply: reply,
    selected: newSearch ? -1 : Math.min(s.selected, reply.count - 1),
    scrollReset: newSearch ? s.scrollReset + 1 : s.scrollReset,
    menu: null,
  });
}

async function runSearch(typed: boolean): Promise<SearchReply | null> {
  const seq = ++searchSeq;
  const t0 = performance.now();
  const request = useUi.getState().request;
  try {
    const reply = await api.search(request);
    if (seq !== searchSeq) return null;
    applyReply(reply, true, typed ? t0 : null);
    return reply;
  } catch (e) {
    useUi.setState({ message: String(e) });
    return null;
  }
}

function setRequest(patch: Partial<SearchRequest>, typed = false): void {
  useUi.setState((s) => ({ request: { ...s.request, ...patch } }));
  void runSearch(typed);
  noteNav(!typed);
}

export const OPTION_LABELS: Record<OptionKey, string> = {
  matchCase: "Match Case",
  matchWholeWord: "Match Whole Word",
  matchPath: "Match Path",
  matchDiacritics: "Match Diacritics",
  matchPrefix: "Match Prefix",
  matchSuffix: "Match Suffix",
  ignorePunctuation: "Ignore Punctuation",
  ignoreWhitespace: "Ignore White-space",
  regex: "Enable Regex",
};

/** Status bar indicators of the active options (SB-004). */
export const OPTION_BADGES: Record<OptionKey, string> = {
  matchCase: "CASE",
  matchWholeWord: "WORD",
  matchPath: "PATH",
  matchDiacritics: "DIAC",
  matchPrefix: "PREFIX",
  matchSuffix: "SUFFIX",
  ignorePunctuation: "NOPUNC",
  ignoreWhitespace: "NOWS",
  regex: "REGEX",
};

export const actions = {
  setText(text: string): void {
    setRequest({ text }, true);
    if (useUi.getState().settings["search_history_always_suggest"] === "1") void actions.suggest(text);
    else if (useUi.getState().suggestions) useUi.setState({ suggestions: null });
  },
  toggleOption(key: OptionKey): void {
    setRequest({ [key]: !useUi.getState().request[key] });
  },
  setFilter(filter: string): void {
    const f = useUi.getState().lists.filters.find((x) => x.name === filter);
    setRequest({ filter: f && f.search.trim() !== "" ? f.name : "" });
  },
  /** Click on a column header: the same column flips the order; a new one
   * starts ascending for text columns and descending for size and date. */
  sortBy(sort: SortKey): void {
    const s = useUi.getState().request;
    const descending = s.sort === sort ? !s.descending : sort === "size" || sort === "dateModified";
    setRequest({ sort, descending });
  },
  search(): void {
    void runSearch(false);
  },
  /** Back, Forward and Home (HIST-009). */
  navigate(to: "back" | "forward" | "home"): void {
    window.clearTimeout(navTimer);
    const r =
      to === "back"
        ? nav.back()
        : to === "forward"
          ? nav.forward()
          : { ...initialRequest, sort: useUi.getState().request.sort, descending: useUi.getState().request.descending };
    if (!r) return;
    useUi.setState({ request: r, suggestions: null });
    void runSearch(false);
    if (to === "home") nav.push(r);
  },
  /** Applies a bookmark (BM-001): its search, settings, filter and sort. */
  openBookmark(b: Bookmark): void {
    const s = useUi.getState().request;
    setRequest({
      text: b.search,
      ...b.flags,
      filter: b.filter,
      sort: b.sort === "" ? s.sort : b.sort,
      descending: b.sort === "" ? s.descending : b.descending,
    });
  },
  select(row: number, reveal = true): void {
    useUi.setState((s) => {
      if (s.count === 0) return { selected: -1 };
      const selected = Math.max(0, Math.min(s.count - 1, row));
      return { selected, reveal: reveal ? s.reveal + 1 : s.reveal };
    });
  },
  /** The selected row, or the first one when nothing is selected. */
  target(): number {
    const s = useUi.getState();
    if (s.count === 0) return -1;
    return s.selected >= 0 ? s.selected : 0;
  },
  /** Enter in the search box (KEY-003, HIST-001, HIST-008): records the
   * search, selects the result with the highest run count (or the first)
   * and moves the focus to the list. */
  async enterFromSearch(): Promise<void> {
    const s = useUi.getState();
    useUi.setState({ suggestions: null });
    void api.recordSearch(s.request.text);
    noteNav(true);
    const top = await api.topRunRow(s.viewId).catch(() => null);
    if (useUi.getState().viewId !== s.viewId) return;
    actions.select(top ?? 0);
    useUi.setState((x) => ({ focusList: x.focusList + 1 }));
  },
  async open(row: number, reveal: boolean): Promise<void> {
    const { viewId, request } = useUi.getState();
    if (row < 0) return;
    try {
      await api.openResult(viewId, row, reveal);
      // An action on a result records the search (HIST-001).
      void api.recordSearch(request.text);
      rowCache.reset(viewId, useUi.getState().count, true);
      useUi.setState((s) => ({ rowsVersion: s.rowsVersion + 1 }));
    } catch (e) {
      useUi.setState({ message: String(e) });
    }
  },
  async copyPath(row: number): Promise<void> {
    const { viewId } = useUi.getState();
    if (row < 0) return;
    try {
      const path = await api.fullPath(viewId, row);
      await navigator.clipboard.writeText(path);
      useUi.setState({ message: `Copied ${path}` });
    } catch (e) {
      useUi.setState({ message: String(e) });
    }
  },
  async copyName(row: number): Promise<void> {
    const r = rowCache.get(row);
    if (!r) return;
    await navigator.clipboard.writeText(r.name);
    useUi.setState({ message: `Copied ${r.name}` });
  },
  setStatus(status: IndexStatus): void {
    useUi.setState({ status });
  },
  setInfo(info: AppInfo): void {
    useUi.setState({ info });
  },
  openMenu(menu: MenuState | null): void {
    useUi.setState({ menu });
  },
  openDialog(dialog: Dialog | null): void {
    useUi.setState({ dialog, menu: null, suggestions: null });
  },
  setLatency(latencyMs: number): void {
    useUi.setState((s) => ({ latencyMs, latencies: [...s.latencies.slice(-199), latencyMs] }));
  },
  async loadLists(): Promise<void> {
    try {
      const [lists, settings] = await Promise.all([api.getLists(), api.getSettings()]);
      useUi.setState({ lists, settings: Object.fromEntries(settings) });
    } catch {
      // Not in the app (tests, the Vite page alone).
    }
  },
  async saveLists(patch: Partial<Lists>): Promise<void> {
    try {
      if (patch.filters) await api.setFilters(patch.filters);
      if (patch.bookmarks) await api.setBookmarks(patch.bookmarks);
      if (patch.macros) await api.setMacros(patch.macros);
      await actions.loadLists();
      // The filter or a macro may have changed what the search finds.
      const r = useUi.getState().request;
      if (r.filter !== "" && !useUi.getState().lists.filters.some((f) => f.name === r.filter)) {
        setRequest({ filter: "" });
      } else {
        void runSearch(false);
      }
    } catch (e) {
      useUi.setState({ message: String(e) });
    }
  },
  async saveSettings(values: Record<string, string>): Promise<void> {
    await api.setSettings(Object.entries(values));
    await actions.loadLists();
    void runSearch(false);
  },
  /** Shows history suggestions for the typed text (HIST-003). */
  async suggest(typed: string): Promise<void> {
    try {
      const list = await api.searchSuggestions(typed);
      if (useUi.getState().request.text !== typed) return;
      useUi.setState({ suggestions: list.length > 0 ? list : null });
    } catch {
      useUi.setState({ suggestions: null });
    }
  },
  closeSuggestions(): void {
    useUi.setState({ suggestions: null });
  },
  /** Takes a suggestion into the search box. */
  takeSuggestion(text: string): void {
    useUi.setState({ suggestions: null });
    setRequest({ text });
  },
  /** "Add to filters..." (FLT-007): the current search as a new filter. */
  addSearchAsFilter(name: string): void {
    const s = useUi.getState();
    const filters = [
      ...s.lists.filters,
      { name, search: s.request.text, flags: flagsOf(s.request), macroName: "", key: "" },
    ];
    void actions.saveLists({ filters });
  },
};
