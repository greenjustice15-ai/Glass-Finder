// UI state (Zustand): the search request, the current view, the index
// status and the selection. Searches go to the shell on every keystroke; the
// shell cancels the one still running, and replies to older requests are
// dropped here.

import { create } from "zustand";
import { api, type AppInfo, type IndexStatus, type SearchReply, type SearchRequest, type SortKey } from "./api";
import { RowCache } from "./rowCache";

export type OptionKey = "matchCase" | "matchWholeWord" | "matchPath" | "matchDiacritics";

export interface MenuState {
  x: number;
  y: number;
  row: number;
}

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
}

export const initialRequest: SearchRequest = {
  text: "",
  sort: "name",
  descending: false,
  matchCase: false,
  matchWholeWord: false,
  matchPath: false,
  matchDiacritics: false,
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
}));

export const rowCache = new RowCache(api.getRows, () =>
  useUi.setState((s) => ({ rowsVersion: s.rowsVersion + 1 })),
);

/** Keystroke time of the typed search whose rows are not painted yet. */
export const pendingLatency = { viewId: 0, t0: 0 };

let searchSeq = 0;

function sameRequest(a: SearchRequest, b: SearchRequest): boolean {
  return (
    a.text === b.text &&
    a.sort === b.sort &&
    a.descending === b.descending &&
    a.matchCase === b.matchCase &&
    a.matchWholeWord === b.matchWholeWord &&
    a.matchPath === b.matchPath &&
    a.matchDiacritics === b.matchDiacritics
  );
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

async function runSearch(typed: boolean): Promise<void> {
  const seq = ++searchSeq;
  const t0 = performance.now();
  const request = useUi.getState().request;
  try {
    const reply = await api.search(request);
    if (seq !== searchSeq) return;
    applyReply(reply, true, typed ? t0 : null);
  } catch (e) {
    useUi.setState({ message: String(e) });
  }
}

export const actions = {
  setText(text: string): void {
    useUi.setState((s) => ({ request: { ...s.request, text } }));
    void runSearch(true);
  },
  toggleOption(key: OptionKey): void {
    useUi.setState((s) => ({ request: { ...s.request, [key]: !s.request[key] } }));
    void runSearch(false);
  },
  /** Click on a column header: the same column flips the order; a new one
   * starts ascending for text columns and descending for size and date. */
  sortBy(sort: SortKey): void {
    useUi.setState((s) => {
      const descending =
        s.request.sort === sort ? !s.request.descending : sort === "size" || sort === "dateModified";
      return { request: { ...s.request, sort, descending } };
    });
    void runSearch(false);
  },
  search(): void {
    void runSearch(false);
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
  async open(row: number, reveal: boolean): Promise<void> {
    const { viewId } = useUi.getState();
    if (row < 0) return;
    try {
      await api.openResult(viewId, row, reveal);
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
  setLatency(latencyMs: number): void {
    useUi.setState((s) => ({ latencyMs, latencies: [...s.latencies.slice(-199), latencyMs] }));
  },
};
