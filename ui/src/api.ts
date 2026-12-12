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

/** Inclusive row ranges (a selection). */
export type Ranges = [number, number][];

/** What a file action did (src-tauri/src/actions.rs). */
export interface Outcome {
  finished: boolean;
  message: string;
  failed: [string, string][];
}

/** A planned rename and its problem, if any. */
export interface PlannedRename {
  from: string;
  to: string;
  problem: string | null;
}

/** How the multi-file rename makes names (src-tauri/src/fileops.rs). */
export type RenameRule =
  | { mode: "format"; old: string; new: string }
  | { mode: "replace"; find: string; replace: string; matchCase: boolean }
  | { mode: "regex"; pattern: string; replace: string; matchCase: boolean }
  | { mode: "case"; case: "upper" | "lower" | "title" }
  | { mode: "number"; before: string; after: string; start: number; step: number; digits: number; keepExtension: boolean }
  | { mode: "list"; names: string[] };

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
  /** The file list searched in place of the index (EFU-008). */
  fileList: string | null;
  /** Index > Pause Updates is on (IDX-049). */
  paused: boolean;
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
  selectedPaths: (viewId: number, ranges: Ranges) => invoke<string[]>("selected_paths", { viewId, ranges }),
  copyFiles: (viewId: number, ranges: Ranges, cut: boolean) => invoke<number>("copy_files", { viewId, ranges, cut }),
  pasteFiles: (viewId: number, row: number) => invoke<Outcome>("paste_files", { viewId, row }),
  deleteFiles: (viewId: number, ranges: Ranges, permanent: boolean) =>
    invoke<Outcome>("delete_files", { viewId, ranges, permanent }),
  renameItems: (viewId: number, ranges: Ranges, names: string[]) =>
    invoke<Outcome>("rename_items", { viewId, ranges, names }),
  renamePreview: (viewId: number, ranges: Ranges, rule: RenameRule) =>
    invoke<PlannedRename[]>("rename_preview", { viewId, ranges, rule }),
  renameMany: (viewId: number, ranges: Ranges, rule: RenameRule) =>
    invoke<Outcome>("rename_many", { viewId, ranges, rule }),
  transferFiles: (viewId: number, ranges: Ranges, op: "copy" | "move", folder: string | null) =>
    invoke<Outcome | null>("transfer_files", { viewId, ranges, op, folder }),
  showProperties: (viewId: number, ranges: Ranges) => invoke<void>("show_properties", { viewId, ranges }),
  shellMenu: (viewId: number, ranges: Ranges, at: [number, number] | null, extended: boolean, own: string[]) =>
    invoke<string>("shell_menu", { viewId, ranges, at, extended, own }),
  dragOut: (viewId: number, ranges: Ranges) => invoke<boolean>("drag_out", { viewId, ranges }),
  undoLast: () => invoke<Outcome>("undo_last"),
  undoList: () => invoke<string[]>("undo_list"),
  exportResults: (viewId: number, ranges: Ranges, columns: string[]) =>
    invoke<string | null>("export_results", { viewId, ranges, columns }),
  openRows: (viewId: number, ranges: Ranges, reveal: boolean) => invoke<number>("open_rows", { viewId, ranges, reveal }),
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
  setZoom: (zoom: number) => invoke<void>("set_zoom", { zoom }),
  getOptions: () => invoke<OptionsDto>("get_options"),
  setOptions: (values: [string, string][]) => invoke<void>("set_options", { values }),
  exportSettings: () => invoke<string | null>("export_settings"),
  importSettings: () => invoke<[number, string[]] | null>("import_settings"),
  indexDrives: () => invoke<DriveRow[]>("index_drives"),
  driveChoice: (letter: string, on: boolean, monitor = false) =>
    invoke<[string, string][]>("drive_choice", { letter, on, monitor }),
  pickFolder: () => invoke<string | null>("pick_folder"),
  pickFileList: () => invoke<string | null>("pick_file_list"),
  rescan: (name: string | null) => invoke<void>("rescan", { name }),
  openFileList: (path: string | null) => invoke<string | null>("open_file_list", { path }),
  closeFileList: () => invoke<boolean>("close_file_list"),
  exitApp: () => invoke<void>("exit_app"),
  setPaused: (on: boolean) => invoke<void>("set_paused", { on }),
  updateIndexes: () => invoke<void>("update_indexes"),
  journalRows: (action: string, text: string) =>
    invoke<{ rows: JournalRow[]; total: number; actions: string[] }>("journal_rows", { action, text }),
  journalExport: (action: string, text: string) => invoke<string | null>("journal_export", { action, text }),
  journalClear: () => invoke<void>("journal_clear"),
  revealPath: (path: string) => invoke<void>("reveal_path", { path }),
  editorState: () => invoke<EditorState>("editor_state"),
  editorAction: (action: EditorActionName, rows: number[] = []) =>
    invoke<{ state: EditorState; message: string }>("editor_action", { action, rows }),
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

/** What an Options setting holds (M3.6; `options.rs`). */
export type OptionKind =
  | { type: "bool" }
  | { type: "number"; min: number; max: number }
  | { type: "text" }
  | { type: "choice"; options: [string, string][] }
  | { type: "hotkey" }
  | { type: "list"; pick: "folder" | "file" | "text" };

/** One setting of the Options dialog. */
export interface OptionDef {
  key: string;
  page: string;
  label: string;
  kind: OptionKind;
  /** Not acted on yet: why, or the milestone that will. */
  later: string | null;
  /** Applied when Glass Finder starts next. */
  restart: boolean;
}

/** The Options dialog's pages, settings and every key's value and default. */
export interface OptionsDto {
  pages: [string, string][];
  options: OptionDef[];
  values: [string, string, string][];
}

/** A drive for the volume pages of the Options (M3.7). */
export interface DriveRow {
  letter: string;
  kind: "fixed" | "removable" | "remote" | "other";
  fileSystem: string;
  family: "ntfs" | "refs" | "fat" | "network" | "none";
  included: boolean;
  /** Its changes are followed (drives that are crawled, not served). */
  monitored: boolean;
}

/** A row of the File List Editor (EFU-010). */
export interface FileListRow {
  path: string;
  folder: boolean;
  size: number | null;
  modified: number | null;
  created: number | null;
  attributes: number | null;
}

export interface EditorState {
  path: string | null;
  changed: boolean;
  rows: FileListRow[];
}

export type EditorActionName =
  | "new"
  | "open"
  | "import"
  | "add_file"
  | "add_folder"
  | "remove"
  | "dedupe"
  | "update"
  | "save"
  | "save_as"
  | "export";

/** A row of the Index Journal (IDX-048). */
export interface JournalRow {
  id: number;
  /** FILETIME. */
  date: number;
  action: string;
  path: string;
}
