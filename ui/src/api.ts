// Typed access to the Tauri shell (src-tauri/src/app.rs). The shapes mirror
// the serde types in src-tauri/src/core.rs (camelCase).

import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";

/** A column's property name (`name`, `size`, `extension`, ...). */
export type SortKey = string;

export interface SearchRequest {
  text: string;
  sort: SortKey;
  descending: boolean;
  /** Secondary and tertiary sort columns; empty for none. */
  secondarySort: SortKey;
  secondaryDescending: boolean;
  tertiarySort: SortKey;
  tertiaryDescending: boolean;
  /** Mix folders and files in the name order. */
  sortMix: boolean;
  matchCase: boolean;
  matchWholeWord: boolean;
  matchPath: boolean;
  matchDiacritics: boolean;
  matchPrefix: boolean;
  matchSuffix: boolean;
  ignorePunctuation: boolean;
  ignoreWhitespace: boolean;
  /** The whole search is one regular expression (Ctrl+R). */
  regex: boolean;
  /** The active filter's name; empty for none. */
  filter: string;
}

export interface SearchReply {
  viewId: number;
  count: number;
  cancelled: boolean;
  refined: boolean;
  searchMs: number;
  sortMs: number;
  request: SearchRequest;
}

export interface Row {
  name: string;
  path: string;
  folder: boolean;
  size: number | null;
  /** Milliseconds since 1970 (UTC). */
  modified: number | null;
  /** Matched text in `name`: `[start, end)` in UTF-16 code units; absent when none. */
  nameHighlights?: [number, number][];
  /** Matched text in `path`. */
  pathHighlights?: [number, number][];
  /** Run history: how often it was opened; absent when never. */
  runCount?: number;
  /** When it was last opened (ms since 1970). */
  dateRun?: number;
  /** Values of the extra columns asked for, in that order (dates in ms). */
  values?: (number | string | null)[];
}

/** A column the results can show (src-tauri/src/columns.rs). */
export interface ColumnInfo {
  name: string;
  title: string;
  kind: string;
  available: boolean;
  core: boolean;
}

export interface SelectionSummary {
  count: number;
  files: number;
  folders: number;
  /** Total size of the files (and folders, when asked), bytes. */
  size: number;
}

export interface RowsReply {
  viewId: number;
  start: number;
  rows: Row[];
  stale: boolean;
}

export interface IndexStatus {
  state: "empty" | "indexing" | "ready";
  found: number;
  folders: number;
  errors: number;
  elapsedMs: number;
  indexed: number;
  partial: boolean;
  roots: string[];
  indexBytes: number;
  workingSet: number | null;
  privateBytes: number | null;
  /** The index shown was loaded from the one saved at this time (ms since
   * 1970) and the running crawl has not replaced it yet. */
  snapshotSavedMs: number | null;
  /** How long loading the saved index took. */
  snapshotLoadMs: number | null;
  /** How the index was read: crawled, or from the MFT through the service. */
  source: "crawl" | "service";
  /** Volumes whose changes are followed live (USN journal). */
  liveVolumes: number;
  /** Entries changed by live updates since the index was read. */
  liveChanges: number;
  /** The index came from the saved index plus the USN journals since it was
   * saved, without reading the volumes; `elapsedMs` is the time until it was
   * followed live. */
  replay: boolean;
}

export interface AppInfo {
  version: string;
  hotkey: string;
  hotkeyRegistered: boolean;
  /** The window runs the built-in benchmark. */
  benchmark: boolean;
}

export interface MatchFlags {
  matchCase: boolean;
  matchWholeWord: boolean;
  matchPath: boolean;
  matchDiacritics: boolean;
  matchPrefix: boolean;
  matchSuffix: boolean;
  ignorePunctuation: boolean;
  ignoreWhitespace: boolean;
  regex: boolean;
}

export interface Filter {
  name: string;
  search: string;
  flags: MatchFlags;
  macroName: string;
  /** Keyboard shortcut such as `Ctrl+Shift+1`; empty for none. */
  key: string;
}

export interface Bookmark {
  name: string;
  folder: string;
  search: string;
  flags: MatchFlags;
  filter: string;
  /** A sort key, or empty to keep the current sort. */
  sort: SortKey | "";
  descending: boolean;
  macroName: string;
  key: string;
}

export interface UserMacro {
  name: string;
  search: string;
}

export interface Lists {
  filters: Filter[];
  bookmarks: Bookmark[];
  macros: UserMacro[];
}

export interface SearchHistoryItem {
  search: string;
  count: number;
  date: number;
}

export interface RunHistoryItem {
  path: string;
  count: number;
  date: number;
}

/** The Advanced Search dialog's fields (src-tauri/src/userapi.rs, AdvancedDto). */
export interface AdvancedFields {
  allWords: string;
  anyWords: string;
  noneWords: string;
  phrase: string;
  matchCase: boolean;
  wholeWords: boolean;
  diacritics: boolean;
  regex: boolean;
  folder: string;
  subfolders: boolean;
  filter: string;
  extensions: string;
  content: string;
  contentCase: boolean;
  contentWholeWords: boolean;
  size: "any" | "is" | "lessThan" | "moreThan" | "between";
  sizeValue: string;
  sizeValue2: string;
  dateField: "modified" | "created" | "accessed" | "run";
  date: string;
  attributes: string;
  notAttributes: string;
}

export const api = {
  search: (request: SearchRequest) => invoke<SearchReply>("search", { request }),
  getRows: (viewId: number, start: number, count: number, columns: string[] = []) =>
    invoke<RowsReply>("get_rows", { viewId, start, count, columns }),
  getColumns: () => invoke<ColumnInfo[]>("get_columns"),
  findRow: (viewId: number, prefix: string, from: number) =>
    invoke<number | null>("find_row", { viewId, prefix, from }),
  selectionSummary: (viewId: number, ranges: [number, number][], includeFolders: boolean) =>
    invoke<SelectionSummary | null>("selection_summary", { viewId, ranges, includeFolders }),
  getStatus: () => invoke<IndexStatus>("get_status"),
  fullPath: (viewId: number, row: number) => invoke<string>("full_path", { viewId, row }),
  openResult: (viewId: number, row: number, reveal: boolean) =>
    invoke<void>("open_result", { viewId, row, reveal }),
  rebuildIndex: () => invoke<void>("rebuild_index"),
  getLists: () => invoke<Lists>("get_lists"),
  setFilters: (filters: Filter[]) => invoke<void>("set_filters", { filters }),
  setBookmarks: (bookmarks: Bookmark[]) => invoke<void>("set_bookmarks", { bookmarks }),
  setMacros: (macros: UserMacro[]) => invoke<void>("set_macros", { macros }),
  searchSuggestions: (typed: string) => invoke<string[]>("search_suggestions", { typed }),
  recordSearch: (text: string) => invoke<void>("record_search", { text }),
  getSearchHistory: (order: "search" | "count" | "date") =>
    invoke<SearchHistoryItem[]>("get_search_history", { order }),
  clearSearchHistory: () => invoke<void>("clear_search_history"),
  getRunHistory: () => invoke<RunHistoryItem[]>("get_run_history"),
  clearRunHistory: () => invoke<void>("clear_run_history"),
  setRunCount: (viewId: number, row: number, count: number) =>
    invoke<void>("set_run_count", { viewId, row, count }),
  topRunRow: (viewId: number) => invoke<number | null>("top_run_row", { viewId }),
  getSettings: () => invoke<[string, string][]>("get_settings"),
  setSettings: (values: [string, string][]) => invoke<void>("set_settings", { values }),
  advancedSearchText: (fields: AdvancedFields) => invoke<string>("advanced_search_text", { fields }),
  uiReady: () => invoke<void>("ui_ready"),
  hideWindow: () => invoke<void>("hide_window"),
  appInfo: () => invoke<AppInfo>("app_info"),
  benchmarkDone: (report: unknown) => invoke<void>("benchmark_done", { report }),
};

export const events = {
  onResultsChanged: (f: (r: SearchReply) => void): Promise<UnlistenFn> =>
    listen<SearchReply>("results_changed", (e) => f(e.payload)),
  onIndexStatus: (f: (s: IndexStatus) => void): Promise<UnlistenFn> =>
    listen<IndexStatus>("index_status", (e) => f(e.payload)),
  onFocusSearch: (f: () => void): Promise<UnlistenFn> => listen("focus_search", () => f()),
};
