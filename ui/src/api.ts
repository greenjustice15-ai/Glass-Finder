// Typed access to the Tauri shell (src-tauri/src/app.rs). The shapes mirror
// the serde types in src-tauri/src/core.rs (camelCase).

import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";

export type SortKey = "name" | "path" | "size" | "dateModified";

export interface SearchRequest {
  text: string;
  sort: SortKey;
  descending: boolean;
  matchCase: boolean;
  matchWholeWord: boolean;
  matchPath: boolean;
  matchDiacritics: boolean;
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

export const api = {
  search: (request: SearchRequest) => invoke<SearchReply>("search", { request }),
  getRows: (viewId: number, start: number, count: number) =>
    invoke<RowsReply>("get_rows", { viewId, start, count }),
  getStatus: () => invoke<IndexStatus>("get_status"),
  fullPath: (viewId: number, row: number) => invoke<string>("full_path", { viewId, row }),
  openResult: (viewId: number, row: number, reveal: boolean) =>
    invoke<void>("open_result", { viewId, row, reveal }),
  rebuildIndex: () => invoke<void>("rebuild_index"),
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
