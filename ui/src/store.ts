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
  type ColumnInfo,
  type Outcome,
  type Ranges,
  type IndexStatus,
  type Lists,
  type MatchFlags,
  type SearchReply,
  type SearchRequest,
  type SortKey,
} from "./api";
import {
  type ColumnLayout,
  DEFAULT_COLUMNS,
  DEFAULT_DISPLAY,
  type DisplaySettings,
  cellText,
  formatColumns,
  infoOf,
  parseColumns,
  resizeColumn,
  type SizeFormat,
  type SizeStandard,
  valueColumns,
} from "./columns";
import { applyAppearance } from "./appearance";
import { NavHistory } from "./nav";
import * as Sel from "./selection";
import { RowCache } from "./rowCache";
import { SORT_SHORTCUTS } from "./columns";
import { formatOverrides, type Overrides, parseOverrides } from "./keymap";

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
  | { kind: "historyOptions" }
  | { kind: "options"; page?: string }
  | { kind: "addColumns" }
  | { kind: "keyboard" }
  | { kind: "rename" }
  | { kind: "undoHistory" }
  | { kind: "fileListEditor" }
  | { kind: "indexJournal" };

export interface UiState {
  request: SearchRequest;
  viewId: number;
  count: number;
  lastReply: SearchReply | null;
  status: IndexStatus | null;
  info: AppInfo | null;
  /** The focused row (keyboard), -1 for none. */
  selected: number;
  /** The selected rows (M3.4). */
  selection: Sel.Selection;
  /** Shown columns, in order, with widths. */
  columns: ColumnLayout[];
  /** Every column the results can show. */
  columnInfo: ColumnInfo[];
  /** Size format and standard. */
  display: DisplaySettings;
  /** Changed keyboard shortcuts (keymap.ts). */
  keymap: Overrides;
  /** The UI scale (1 = 100%; OPTS-002). */
  zoom: number;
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
  /** The row being renamed in place (F2), if any. */
  renaming: number | null;
  /** What Edit > Undo would undo, newest first. */
  undoLabels: string[];
  message: string | null;
  lists: Lists;
  settings: Record<string, string>;
  dialog: Dialog | null;
  /** Search history suggestions shown under the search box. */
  suggestions: string[] | null;
  /** Bumped when the list should take the keyboard focus. */
  focusList: number;
  /** Bumped when the search box should take the keyboard focus. */
  focusSearch: number;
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
  secondarySort: "",
  secondaryDescending: false,
  tertiarySort: "",
  tertiaryDescending: false,
  sortMix: false,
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
  selection: Sel.NONE,
  columns: DEFAULT_COLUMNS,
  columnInfo: [],
  display: DEFAULT_DISPLAY,
  keymap: {},
  zoom: 1,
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
  focusSearch: 0,
  renaming: null,
  undoLabels: [],
}));

export const rowCache = new RowCache(
  (viewId, start, count) => api.getRows(viewId, start, count, valueColumns(useUi.getState().columns)),
  () =>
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
    a.secondarySort === b.secondarySort &&
    a.secondaryDescending === b.secondaryDescending &&
    a.tertiarySort === b.tertiarySort &&
    a.tertiaryDescending === b.tertiaryDescending &&
    a.sortMix === b.sortMix &&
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
    selected: newSearch && clearOnSearch() ? -1 : Math.min(s.selected, reply.count - 1),
    selection: newSearch && clearOnSearch() ? Sel.NONE : Sel.clamp(s.selection, reply.count),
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

let delayTimer: number | undefined;
let textTimer: number | undefined;

/// The keys under which the last match options are kept for "Use last
/// value" on the Home page (OPTS-003; Everything's names).
export const LAST_KEYS: Record<OptionKey, string> = {
  matchCase: "match_case",
  matchWholeWord: "match_whole_word",
  matchPath: "match_path",
  matchDiacritics: "match_diacritics",
  matchPrefix: "match_prefix",
  matchSuffix: "match_suffix",
  ignorePunctuation: "ignore_punctuation",
  ignoreWhitespace: "ignore_whitespace",
  regex: "regex",
};

/** What a new window starts with for a match option: `home_*` 1 = on,
 * 0 = off, 2 = the last value (OPTS-003). */
export function homeFlag(settings: Record<string, string>, key: OptionKey): boolean | null {
  const home = settings[`home_${LAST_KEYS[key]}`] ?? "2";
  if (home === "1") return true;
  if (home === "0") return false;
  const last = settings[LAST_KEYS[key]];
  return last === undefined ? null : last === "1";
}

function setRequest(patch: Partial<SearchRequest>, typed = false): void {
  useUi.setState((s) => ({ request: { ...s.request, ...patch } }));
  noteNav(!typed);
  window.clearTimeout(delayTimer);
  const settings = useUi.getState().settings;
  if (patch.text !== undefined && settings["home_search"] === "1") {
    // The last search text, for the Home page's "Use last value".
    window.clearTimeout(textTimer);
    const text = patch.text;
    textTimer = window.setTimeout(() => void api.setSettings([["search", text]]).catch(() => {}), 1000);
  }
  // Search as you type and the search delay (OPTS-004); Enter searches
  // when typing does not.
  if (typed && settings["search_as_you_type"] === "0") return;
  const delay = typed ? Number(settings["search_delay"] ?? 0) : 0;
  if (delay > 0) delayTimer = window.setTimeout(() => void runSearch(typed), delay);
  else void runSearch(typed);
}

/** Runs the typed search now (Enter with `search_as_you_type` off). */
export function searchNow(): void {
  window.clearTimeout(delayTimer);
  void runSearch(true);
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

export type SelectMode = "single" | "extend" | "extendKeep" | "toggle" | "focus";

let columnsTimer: number | undefined;

/** Whether a new search clears the selection (`clear_selection_on_search`,
 * SEL-004; on by default). */
function clearOnSearch(): boolean {
  return useUi.getState().settings["clear_selection_on_search"] !== "0";
}

/** A new sort column starts descending for sizes and dates when the
 * settings say so (SORT-003). */
function descendingFirst(sort: SortKey): boolean {
  const settings = useUi.getState().settings;
  const info = useUi.getState().columnInfo.find((c) => c.name === sort);
  const kind = info?.kind ?? (sort === "size" ? "size" : sort.startsWith("date") ? "date" : "text");
  if (kind === "size") return settings["size_descending_first"] !== "0";
  if (kind === "date") return settings["date_descending_first"] !== "0";
  return false;
}

/** Saves the sort in the INI (Everything's keys), so it is kept. */
function saveSort(): void {
  const r = useUi.getState().request;
  const b = (x: boolean) => (x ? "1" : "0");
  void api
    .setSettings([
      ["sort", r.sort],
      ["sort_ascending", b(!r.descending)],
      ["secondary_sort", r.secondarySort],
      ["secondary_sort_ascending", b(!r.secondaryDescending)],
      ["tertiary_sort", r.tertiarySort],
      ["tertiary_sort_ascending", b(!r.tertiaryDescending)],
      ["sort_mix", b(r.sortMix)],
    ])
    .catch(() => {});
}

export const actions = {
  setText(text: string): void {
    setRequest({ text }, true);
    if (useUi.getState().settings["search_history_always_suggest"] === "1") void actions.suggest(text);
    else if (useUi.getState().suggestions) useUi.setState({ suggestions: null });
  },
  toggleOption(key: OptionKey): void {
    const on = !useUi.getState().request[key];
    setRequest({ [key]: on });
    // Kept for "Use last value" (OPTS-003).
    void api.setSettings([[LAST_KEYS[key], on ? "1" : "0"]]).catch(() => {});
  },
  setFilter(filter: string): void {
    const f = useUi.getState().lists.filters.find((x) => x.name === filter);
    setRequest({ filter: f && f.search.trim() !== "" ? f.name : "" });
  },
  /** Click on a column header (SORT-001, SORT-003): the same column flips
   * the order; a new one starts ascending, or descending for sizes and dates
   * when `size_descending_first` and `date_descending_first` say so. With
   * `secondary`, the column becomes the secondary sort (Shift+click,
   * SORT-004). */
  sortBy(sort: SortKey, secondary = false): void {
    const s = useUi.getState().request;
    const first = descendingFirst(sort);
    if (secondary && sort !== s.sort) {
      const descending = s.secondarySort === sort ? !s.secondaryDescending : first;
      setRequest({ secondarySort: sort, secondaryDescending: descending, tertiarySort: s.secondarySort === sort ? s.tertiarySort : s.secondarySort, tertiaryDescending: s.secondarySort === sort ? s.tertiaryDescending : s.secondaryDescending });
    } else {
      const descending = s.sort === sort ? !s.descending : first;
      setRequest({ sort, descending });
    }
    saveSort();
  },
  /** Ctrl+1 to Ctrl+9 (KEY-036). */
  sortByShortcut(n: number): void {
    const name = SORT_SHORTCUTS[n - 1];
    if (name) actions.sortBy(name);
  },
  setSortMix(sortMix: boolean): void {
    setRequest({ sortMix });
    saveSort();
  },
  clearSecondarySort(): void {
    setRequest({ secondarySort: "", tertiarySort: "" });
    saveSort();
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
  /** Moves the focus to `row` and selects as `mode` says (SEL-001,
   * KEY-015): `single` (click, arrows), `extend` (Shift), `extendKeep`
   * (Ctrl+Shift), `toggle` (Ctrl+click) or `focus` (Ctrl+arrows). */
  select(row: number, reveal = true, mode: SelectMode = "single"): void {
    useUi.setState((s) => {
      if (s.count === 0) return { selected: -1, selection: Sel.NONE };
      const r = Math.max(0, Math.min(s.count - 1, row));
      const selection =
        mode === "extend"
          ? Sel.extend(s.selection, r)
          : mode === "extendKeep"
            ? Sel.extendKeep(s.selection, r)
            : mode === "toggle"
              ? Sel.toggle(s.selection, r)
              : mode === "focus"
                ? Sel.focusOnly(s.selection, r)
                : Sel.single(r);
      return { selected: r, selection, reveal: reveal ? s.reveal + 1 : s.reveal };
    });
  },
  /** Sizes `names` to their widest loaded value (COL-004, Ctrl+Plus). */
  autoFit(names: string[]): void {
    const s = useUi.getState();
    const canvas = document.createElement("canvas").getContext("2d");
    if (!canvas) return;
    canvas.font = "13px 'Segoe UI Variable Text', 'Segoe UI', system-ui, sans-serif";
    const rows = rowCache.loaded(400);
    const values = valueColumns(s.columns);
    let columns = s.columns;
    for (const name of names) {
      const info = infoOf(s.columnInfo, name);
      let w = canvas.measureText(info.title).width + 28;
      for (const r of rows) {
        w = Math.max(w, canvas.measureText(cellText(r, name, info.kind, values, s.display)).width + (name === "name" ? 40 : 20));
      }
      columns = resizeColumn(columns, name, Math.ceil(w));
    }
    actions.setColumns(columns);
  },
  /** "Search <column>..." (COL-005): starts a term for the column. */
  searchColumn(name: string): void {
    const text = useUi.getState().request.text;
    actions.setText(`${text}${text === "" || text.endsWith(" ") ? "" : " "}${name}:`);
    useUi.setState((x) => ({ focusSearch: x.focusSearch + 1 }));
  },
  /** Saves changed keyboard shortcuts (Tools > Keyboard Shortcuts). */
  setKeymap(keymap: Overrides): void {
    useUi.setState({ keymap });
    void api.setSettings([["keyboard_shortcuts", formatOverrides(keymap)]]).catch(() => {});
  },
  /** Ctrl+A (SEL-002). */
  selectAll(): void {
    useUi.setState((s) => ({ selection: { ...Sel.all(s.count), focus: s.selected, anchor: s.selected } }));
  },
  invertSelection(): void {
    useUi.setState((s) => ({ selection: Sel.invert(s.selection, s.count) }));
  },
  /** Space selects the focused row, Ctrl+Space toggles it (KEY-016). */
  selectFocused(toggle: boolean): void {
    const s = useUi.getState();
    if (s.selected < 0) return;
    useUi.setState({ selection: toggle ? Sel.toggle(s.selection, s.selected) : Sel.single(s.selected) });
  },
  /** Shows, hides, moves or resizes columns, saves them and loads the rows
   * of new value columns. */
  setColumns(columns: ColumnLayout[]): void {
    const before = valueColumns(useUi.getState().columns).join(",");
    useUi.setState({ columns });
    if (valueColumns(columns).join(",") !== before) {
      const s = useUi.getState();
      rowCache.reset(s.viewId, s.count, true);
      useUi.setState((x) => ({ rowsVersion: x.rowsVersion + 1 }));
    }
    window.clearTimeout(columnsTimer);
    columnsTimer = window.setTimeout(() => void api.setSettings([["columns", formatColumns(columns)]]).catch(() => {}), 500);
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
  /** The selected rows, or the focused row when nothing is selected. */
  ranges(): Ranges {
    const s = useUi.getState();
    if (s.selection.ranges.length > 0) return s.selection.ranges.map(([a, b]) => [a, b] as [number, number]);
    const row = actions.target();
    return row >= 0 && row < s.count ? [[row, row]] : [];
  },
  /** Runs a file action and shows what it did. */
  async fileAction(run: () => Promise<Outcome | null>): Promise<void> {
    try {
      const out = await run();
      if (!out) return;
      const failed = out.failed.length > 0 ? ` (${out.failed.length} failed: ${out.failed[0]![1]})` : "";
      useUi.setState({ message: `${out.message}${out.finished ? "" : " (cancelled)"}${failed}` });
      void actions.refreshUndo();
    } catch (e) {
      useUi.setState({ message: String(e) });
    }
  },
  /** Enter and Ctrl+Enter on the selection (ACT-001, ACT-002), with the
   * warning for many items (ACT-019). */
  async openSelection(reveal: boolean): Promise<void> {
    const ranges = actions.ranges();
    const n = Sel.count({ ranges, anchor: -1, focus: -1 });
    const threshold = Number(useUi.getState().settings["open_many_files_warning_threshold"] ?? 32);
    if (n === 0) return;
    if (n === 1) return actions.open(ranges[0]![0], reveal);
    if (threshold > 0 && n > threshold && !window.confirm(`Open ${n} items?`)) return;
    const { viewId, request } = useUi.getState();
    try {
      await api.openRows(viewId, ranges, reveal);
      if (useUi.getState().settings["close_on_execute"] === "1") void api.hideWindow();
      void api.recordSearch(request.text);
    } catch (e) {
      useUi.setState({ message: String(e) });
    }
  },
  /** Ctrl+C and Ctrl+X (ACT-005). */
  async copyFiles(cut: boolean): Promise<void> {
    const ranges = actions.ranges();
    if (ranges.length === 0) return;
    try {
      const n = await api.copyFiles(useUi.getState().viewId, ranges, cut);
      useUi.setState({ message: `${cut ? "Cut" : "Copied"} ${n === 1 ? "1 item" : `${n} items`}` });
    } catch (e) {
      useUi.setState({ message: String(e) });
    }
  },
  /** Ctrl+V (ACT-005). */
  pasteFiles(): Promise<void> {
    const row = actions.target();
    if (row < 0) return Promise.resolve();
    return actions.fileAction(() => api.pasteFiles(useUi.getState().viewId, row));
  },
  /** Delete and Shift+Delete (ACT-007); the shell asks to confirm. */
  deleteFiles(permanent: boolean): Promise<void> {
    const ranges = actions.ranges();
    if (ranges.length === 0) return Promise.resolve();
    return actions.fileAction(() => api.deleteFiles(useUi.getState().viewId, ranges, permanent));
  },
  /** F2 (ACT-008): one row is renamed in place, several in the Advanced
   * Rename dialog (ACT-009). */
  startRename(): void {
    const ranges = actions.ranges();
    const n = Sel.count({ ranges, anchor: -1, focus: -1 });
    if (n === 0) return;
    if (n > 1) return actions.openDialog({ kind: "rename" });
    useUi.setState({ renaming: ranges[0]![0], menu: null });
  },
  cancelRename(): void {
    useUi.setState((s) => ({ renaming: null, focusList: s.focusList + 1 }));
  },
  async commitRename(name: string): Promise<void> {
    const row = useUi.getState().renaming;
    useUi.setState((s) => ({ renaming: null, focusList: s.focusList + 1 }));
    if (row === null || name === rowCache.get(row)?.name) return;
    await actions.fileAction(() => api.renameItems(useUi.getState().viewId, [[row, row]], [name]));
  },
  /** Copy To and Move To (ACT-010). */
  transfer(op: "copy" | "move"): Promise<void> {
    const ranges = actions.ranges();
    if (ranges.length === 0) return Promise.resolve();
    return actions.fileAction(() => api.transferFiles(useUi.getState().viewId, ranges, op, null));
  },
  /** Alt+Enter (ACT-011). */
  async properties(): Promise<void> {
    const ranges = actions.ranges();
    if (ranges.length === 0) return;
    try {
      await api.showProperties(useUi.getState().viewId, ranges);
    } catch (e) {
      useUi.setState({ message: String(e) });
    }
  },
  /** The Explorer context menu with Glass Finder's items on top (ACT-012,
   * ACT-013); Glass Finder's own menu when the shell's cannot be shown. */
  async shellMenu(row: number, at: [number, number] | null, extended: boolean): Promise<void> {
    const { viewId, settings, zoom } = useUi.getState();
    // Each item: shown (1), shown with Shift (2) or hidden (0) (OPTS-007).
    const shown = (key: string) => {
      const v = settings[key] ?? "1";
      return v === "1" || (v === "2" && extended);
    };
    const own: [string, () => void][] = (
      [
        ["context_menu_open_path", "Open Path", () => void actions.open(row, true)],
        ["context_menu_copy_full_path", "Copy Full Path", () => void actions.copyPath(row)],
        ["context_menu_copy_name", "Copy Name", () => void actions.copyName(row)],
        [
          "context_menu_set_run_count",
          "Set Run Count...",
          () => actions.openDialog({ kind: "setRunCount", row, count: rowCache.get(row)?.runCount ?? 0 }),
        ],
      ] as [string, string, () => void][]
    )
      .filter(([k]) => shown(k))
      .map(([, l, f]) => [l, f]);
    try {
      // Page pixels to window pixels with the UI scale.
      const scaled: [number, number] | null = at ? [at[0] * zoom, at[1] * zoom] : null;
      const choice = await api.shellMenu(viewId, actions.ranges(), scaled, extended, own.map(([l]) => l));
      if (choice === "rename") actions.startRename();
      else if (choice.startsWith("item:")) own[Number(choice.slice(5))]?.[1]();
    } catch {
      const rect = at ?? [window.innerWidth / 2, window.innerHeight / 2];
      actions.openMenu({ x: rect[0], y: rect[1], row });
    }
  },
  /** Drags the selection out of the window (ACT-014). */
  async dragOut(): Promise<void> {
    const ranges = actions.ranges();
    if (ranges.length === 0) return;
    try {
      await api.dragOut(useUi.getState().viewId, ranges);
    } catch (e) {
      useUi.setState({ message: String(e) });
    }
  },
  /** Ctrl+Z (ACT-015). */
  undo(): Promise<void> {
    return actions.fileAction(() => api.undoLast());
  },
  async refreshUndo(): Promise<void> {
    try {
      useUi.setState({ undoLabels: await api.undoList() });
    } catch {
      // Keeps the old list.
    }
  },
  /** File > Open File List (EFU-008): searches run on the list until it is
   * closed. `path` null asks with the Open dialog. */
  async openFileList(path: string | null): Promise<void> {
    try {
      const opened = await api.openFileList(path);
      if (!opened) return;
      useUi.setState({ message: `File list ` });
      actions.setStatus(await api.getStatus());
      actions.search();
    } catch (e) {
      useUi.setState({ message: String(e) });
    }
  },
  /** Index > Pause Updates (IDX-049). */
  async setPaused(on: boolean): Promise<void> {
    await api.setPaused(on);
    actions.setStatus(await api.getStatus());
  },
  /** File > Close File List: back to the index. */
  async closeFileList(): Promise<void> {
    if (!(await api.closeFileList())) return;
    useUi.setState({ message: null });
    actions.setStatus(await api.getStatus());
    actions.search();
  },
  /** Ctrl+S (ACT-018): every row, or the selection when `selection`. */
  async exportResults(selection: boolean): Promise<void> {
    const s = useUi.getState();
    const ranges = selection ? actions.ranges() : [];
    try {
      const path = await api.exportResults(s.viewId, ranges, s.columns.map((c) => c.name));
      if (path) useUi.setState({ message: `Exported to ${path}` });
    } catch (e) {
      useUi.setState({ message: String(e) });
    }
  },
  async open(row: number, reveal: boolean): Promise<void> {
    const { viewId, request } = useUi.getState();
    if (row < 0) return;
    try {
      await api.openResult(viewId, row, reveal);
      if (useUi.getState().settings["close_on_execute"] === "1") void api.hideWindow();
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
      const ranges = useUi.getState().selection.ranges;
      const many = ranges.length > 0 && Sel.contains(useUi.getState().selection, row) ? await api.selectedPaths(viewId, ranges) : [await api.fullPath(viewId, row)];
      const quote = useUi.getState().settings["double_quote_copy_as_path"] === "1";
      const path = many.map((p) => (quote ? `"${p}"` : p)).join("\r\n");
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
  /** At start: the lists, the settings, the columns and the saved sort. */
  async startup(): Promise<void> {
    await actions.loadLists();
    const s = useUi.getState().settings;
    const columnInfo = await api.getColumns().catch(() => [] as ColumnInfo[]);
    const one = (k: string) => s[k] ?? "";
    const known = (n: string) => n === "" || columnInfo.length === 0 || columnInfo.some((c) => c.name === n);
    // The Home page (OPTS-003): match options, search text, sort, columns.
    const flags: Partial<SearchRequest> = {};
    for (const k of OPTION_KEYS) {
      const v = homeFlag(s, k);
      if (v !== null) flags[k] = v;
    }
    const lastSort = s["home_sort"] !== "0";
    useUi.setState((x) => ({
      columnInfo,
      columns: s["home_columns"] === "0" ? parseColumns(undefined) : parseColumns(s["columns"]).filter((c) => known(c.name)),
      request: !lastSort
        ? { ...x.request, ...flags, text: s["home_search"] === "1" ? (s["search"] ?? "") : x.request.text }
        : {
        ...x.request,
        ...flags,
        text: s["home_search"] === "1" ? (s["search"] ?? "") : x.request.text,
        sort: one("sort") !== "" && known(one("sort")) ? one("sort") : x.request.sort,
        descending: s["sort_ascending"] === undefined ? x.request.descending : s["sort_ascending"] === "0",
        secondarySort: known(one("secondary_sort")) ? one("secondary_sort") : "",
        secondaryDescending: s["secondary_sort_ascending"] === "0",
        tertiarySort: known(one("tertiary_sort")) ? one("tertiary_sort") : "",
        tertiaryDescending: s["tertiary_sort_ascending"] === "0",
        sortMix: s["sort_mix"] === "1",
      },
    }));
  },
  async loadLists(): Promise<void> {
    try {
      const [lists, settings] = await Promise.all([api.getLists(), api.getSettings()]);
      const s = Object.fromEntries(settings);
      useUi.setState({
        lists,
        settings: s,
        keymap: parseOverrides(s["keyboard_shortcuts"]),
        zoom: applyAppearance(s),
        display: {
          sizeFormat: (["auto", "bytes", "kb", "mb"] as SizeFormat[])[Number(s["size_format"] ?? 2)] ?? "kb",
          sizeStandard: (["jedec", "iec", "metric"] as SizeStandard[])[Number(s["size_standard"] ?? 0)] ?? "jedec",
        },
      });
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
