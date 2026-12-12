import { useEffect, useState } from "react";
import type { SelectionSummary } from "../api";
import { formatSizeAs } from "../columns";
import { formatCount, formatDate, formatMegabytes, formatSeconds } from "../format";
import * as Sel from "../selection";
import { api } from "../api";
import { actions, OPTION_BADGES, OPTION_KEYS, rowCache, useUi } from "../store";

function IndexText() {
  const status = useUi((s) => s.status);
  if (!status) return <span>Starting…</span>;
  const roots = status.roots.join(" ");
  const paused = status.paused ? " · updates paused" : "";
  if (status.fileList) {
    const name = status.fileList.split(/[\\/]/).pop() ?? status.fileList;
    return (
      <span
        className="cursor-default font-medium"
        title={`Searching the file list ${status.fileList}. Double-click to close it and search the index again.`}
        onDoubleClick={() => void actions.closeFileList()}
      >
        File list: {name}
      </span>
    );
  }
  if (status.state === "indexing" && status.snapshotSavedMs !== null) {
    const loaded = status.snapshotLoadMs !== null ? `, loaded in ${status.snapshotLoadMs} ms` : "";
    return (
      <span title={`Saved index from ${formatDate(status.snapshotSavedMs)}${loaded}`}>
        {formatCount(status.indexed)} files and folders from the saved index · updating {roots} …{" "}
        {formatCount(status.found)} found ({formatSeconds(status.elapsedMs)})
      </span>
    );
  }
  if (status.state === "indexing") {
    const searchable = status.indexed > 0 ? `, ${formatCount(status.indexed)} searchable` : "";
    return (
      <span>
        Indexing {roots} … {formatCount(status.found)} found{searchable} ({formatSeconds(status.elapsedMs)})
      </span>
    );
  }
  if (status.state === "ready" && status.source === "service") {
    const live =
      status.liveVolumes > 0
        ? ` · live (${formatCount(status.liveChanges)} changes)`
        : " · not following changes";
    if (status.replay) {
      return (
        <span title="Loaded from the saved index and brought up to date from the USN journal through the Glass Finder service">
          {formatCount(status.indexed)} files and folders on {roots}, from the saved index and the journal in{" "}
          {formatSeconds(status.elapsedMs)}
          {live}
          {paused}
        </span>
      );
    }
    return (
      <span title="Read from the NTFS master file table through the Glass Finder service">
        {formatCount(status.indexed)} files and folders on {roots}, read in {formatSeconds(status.elapsedMs)}
        {live}
        {paused}
      </span>
    );
  }
  if (status.state === "ready") {
    return (
      <span title={`${formatCount(status.errors)} folders could not be read`}>
        {formatCount(status.indexed)} files and folders on {roots}, indexed in {formatSeconds(status.elapsedMs)}
        {paused}
      </span>
    );
  }
  return <span>No index yet</span>;
}

/** `p` (0..1) of the samples, nearest rank. */
export function percentile(samples: number[], p: number): number {
  const sorted = [...samples].sort((a, b) => a - b);
  return sorted[Math.min(sorted.length - 1, Math.ceil(p * sorted.length) - 1)] ?? 0;
}

/** Keystroke-to-results time of the last typed search, with the median and
 * p95 of the recent ones (Phase 2 measurement, PROGRESS.md). */
function latencyText(last: number, all: number[]): string {
  const text = `typing → results ${last.toFixed(0)} ms`;
  if (all.length < 5) return text;
  return `${text} (p50 ${percentile(all, 0.5).toFixed(0)}, p95 ${percentile(all, 0.95).toFixed(0)}, n ${all.length})`;
}

/** The active filter (FLT-010: double-click clears it) and the search
 * options that are on (SB-004). */
function Indicators() {
  const request = useUi((s) => s.request);
  const on = OPTION_KEYS.filter((k) => request[k]);
  return (
    <>
      {on.length > 0 && (
        <span className="shrink-0 font-mono text-[10px] opacity-80" title="Search options that are on">
          {on.map((k) => OPTION_BADGES[k]).join(" ")}
        </span>
      )}
      {request.filter !== "" && (
        <span
          className="shrink-0 rounded bg-blue-600 px-1.5 text-white"
          title="Active filter. Double-click to clear it."
          onDoubleClick={() => actions.setFilter("")}
        >
          {request.filter}
        </span>
      )}
    </>
  );
}

/** The result count, and with a selection its count and total size
 * (SB-001; folder sizes with `include_selected_folder_size_in_statusbar`). */
function Counts() {
  const count = useUi((s) => s.count);
  const viewId = useUi((s) => s.viewId);
  const selection = useUi((s) => s.selection);
  const settings = useUi((s) => s.settings);
  const display = useUi((s) => s.display);
  const [summary, setSummary] = useState<SelectionSummary | null>(null);
  const n = Sel.count(selection);
  useEffect(() => {
    setSummary(null);
    if (n === 0 || settings["show_size_in_statusbar"] === "0") return;
    const t = window.setTimeout(() => {
      void api
        .selectionSummary(viewId, selection.ranges, settings["include_selected_folder_size_in_statusbar"] === "1")
        .then(setSummary, () => setSummary(null));
    }, 60);
    return () => window.clearTimeout(t);
  }, [viewId, selection, n, settings]);
  const objects = `${formatCount(count)} ${count === 1 ? "object" : "objects"}`;
  // The selected item in the status bar (OPTS-006).
  const focused = useUi((s) => s.selected);
  const item = n === 1 && settings["show_selected_item_in_statusbar"] === "1" ? rowCache.get(focused) : undefined;
  if (item) {
    const full = item.path === "" ? item.name : `${item.path}\\${item.name}`;
    return (
      <span className="min-w-0 truncate font-medium" title={full}>
        {full}
      </span>
    );
  }
  if (n === 0) return <span className="shrink-0 font-medium">{objects}</span>;
  return (
    <span className="shrink-0 font-medium" title={summary ? `${formatCount(summary.files)} files, ${formatCount(summary.folders)} folders` : undefined}>
      {objects} · {formatCount(n)} selected{summary && summary.size > 0 ? ` · ${formatSizeAs(summary.size, { ...display, sizeFormat: "auto" })}` : ""}
    </span>
  );
}

/** Result count, index status, timings and memory. */
export function StatusBar() {
  const reply = useUi((s) => s.lastReply);
  const latency = useUi((s) => s.latencyMs);
  const latencies = useUi((s) => s.latencies);
  const status = useUi((s) => s.status);
  const message = useUi((s) => s.message);
  const info = useUi((s) => s.info);
  const timing = reply
    ? `search ${reply.searchMs.toFixed(1)} ms${reply.refined ? " (refined)" : ""}, sort ${reply.sortMs.toFixed(1)} ms`
    : "";
  const hotkey = info
    ? info.hotkeyRegistered
      ? `${info.hotkey} shows this window`
      : `${info.hotkey} is used by another program`
    : "";
  return (
    <div className="flex h-6 shrink-0 items-center gap-4 border-t border-neutral-300 bg-neutral-100 px-2 text-xs text-neutral-700 dark:border-neutral-700 dark:bg-neutral-800 dark:text-neutral-300">
      <Counts />
      <span className="min-w-0 flex-1 truncate">{message ?? <IndexText />}</span>
      <Indicators />
      <span className="shrink-0 tabular-nums" title={`${timing}. ${hotkey}`}>
        {latency !== null ? latencyText(latency, latencies) : timing}
      </span>
      {status && (
        <span
          className="shrink-0 tabular-nums"
          title={`Index ${formatMegabytes(status.indexBytes)}, private bytes ${formatMegabytes(status.privateBytes)}`}
        >
          RAM {formatMegabytes(status.workingSet)}
        </span>
      )}
      {status?.state === "ready" && (
        <button
          type="button"
          className="shrink-0 rounded px-1 hover:bg-neutral-200 dark:hover:bg-neutral-700"
          title="Crawl the drives again"
          onClick={() => void api.rebuildIndex()}
        >
          Rebuild
        </button>
      )}
    </div>
  );
}
