import { useCallback, useEffect, useLayoutEffect, useRef, useState } from "react";
import type { Row, SortKey } from "../api";
import { formatDate, formatSize, splitHighlights } from "../format";
import { actions, pendingLatency, rowCache, useUi } from "../store";
import { scrollToShow, visibleRange } from "../virtual";

export const ROW_HEIGHT = 22;

/** Shared by the header and the rows. */
const COLUMNS = "minmax(0,2fr) minmax(0,3fr) 96px 148px";

const HEADERS: { key: SortKey; label: string; align: "left" | "right" }[] = [
  { key: "name", label: "Name", align: "left" },
  { key: "path", label: "Path", align: "left" },
  { key: "size", label: "Size", align: "right" },
  { key: "dateModified", label: "Date Modified", align: "left" },
];

function Header() {
  const sort = useUi((s) => s.request.sort);
  const descending = useUi((s) => s.request.descending);
  return (
    <div
      role="row"
      className="grid h-6 shrink-0 select-none border-b border-neutral-300 bg-neutral-50 text-xs text-neutral-700 dark:border-neutral-700 dark:bg-neutral-800 dark:text-neutral-300"
      style={{ gridTemplateColumns: COLUMNS }}
    >
      {HEADERS.map((h) => (
        <button
          key={h.key}
          type="button"
          role="columnheader"
          aria-sort={sort === h.key ? (descending ? "descending" : "ascending") : "none"}
          onClick={() => actions.sortBy(h.key)}
          className={`flex items-center gap-1 truncate border-r border-neutral-200 px-2 hover:bg-neutral-200 dark:border-neutral-700 dark:hover:bg-neutral-700 ${
            h.align === "right" ? "justify-end" : ""
          }`}
        >
          <span className="truncate">{h.label}</span>
          {sort === h.key && <span aria-hidden>{descending ? "▼" : "▲"}</span>}
        </button>
      ))}
    </div>
  );
}

function FolderIcon() {
  return (
    <svg viewBox="0 0 16 16" className="h-4 w-4 shrink-0" aria-hidden>
      <path d="M1.5 3.5h4.2l1.5 1.5h7.3v8.5h-13z" fill="#f2c94c" stroke="#c9a227" />
    </svg>
  );
}

function FileIcon() {
  return (
    <svg viewBox="0 0 16 16" className="h-4 w-4 shrink-0" aria-hidden>
      <path
        d="M3.5 1.5h6l3 3v10h-9z"
        className="fill-white stroke-neutral-400 dark:fill-neutral-700 dark:stroke-neutral-400"
      />
    </svg>
  );
}

/** Text with the matched parts in bold, as Everything shows them. */
function Highlighted({ text, ranges }: { text: string; ranges: [number, number][] | undefined }) {
  if (!ranges || ranges.length === 0) return <>{text}</>;
  return (
    <>
      {splitHighlights(text, ranges).map((p, i) =>
        p.hit ? (
          <b key={i} className="font-semibold">
            {p.text}
          </b>
        ) : (
          <span key={i}>{p.text}</span>
        ),
      )}
    </>
  );
}

function ResultRow({ row, index, top, selected }: { row: Row | undefined; index: number; top: number; selected: boolean }) {
  return (
    <div
      role="row"
      aria-rowindex={index + 1}
      aria-selected={selected}
      className={`absolute left-0 right-0 grid cursor-default items-center text-[13px] ${
        selected
          ? "bg-blue-600 text-white dark:bg-blue-500"
          : "text-neutral-900 hover:bg-blue-50 dark:text-neutral-100 dark:hover:bg-neutral-800"
      }`}
      style={{ top, height: ROW_HEIGHT, gridTemplateColumns: COLUMNS }}
      onMouseDown={(e) => {
        if (e.button === 0 || e.button === 2) actions.select(index, false);
      }}
      onDoubleClick={() => void actions.open(index, false)}
      onContextMenu={(e) => {
        e.preventDefault();
        actions.select(index, false);
        actions.openMenu({ x: e.clientX, y: e.clientY, row: index });
      }}
    >
      {row ? (
        <>
          <div className="flex min-w-0 items-center gap-1.5 px-2">
            {row.folder ? <FolderIcon /> : <FileIcon />}
            <span className="truncate" title={row.name}>
              <Highlighted text={row.name} ranges={row.nameHighlights} />
            </span>
          </div>
          <div
            className={`truncate px-2 ${selected ? "" : "text-neutral-600 dark:text-neutral-400"}`}
            title={row.path}
          >
            <Highlighted text={row.path} ranges={row.pathHighlights} />
          </div>
          <div className="truncate px-2 text-right tabular-nums">{formatSize(row.size)}</div>
          <div className="truncate px-2 tabular-nums">{formatDate(row.modified)}</div>
        </>
      ) : (
        <div className="col-span-4 mx-2 h-2 rounded bg-neutral-100 dark:bg-neutral-800" />
      )}
    </div>
  );
}

/** The results: a fixed-row-height virtualized list (ARCHITECTURE 9). */
export function ResultsList() {
  const viewId = useUi((s) => s.viewId);
  const count = useUi((s) => s.count);
  const selected = useUi((s) => s.selected);
  const scrollReset = useUi((s) => s.scrollReset);
  const reveal = useUi((s) => s.reveal);
  useUi((s) => s.rowsVersion);
  const status = useUi((s) => s.status);
  const focusList = useUi((s) => s.focusList);

  const scroller = useRef<HTMLDivElement>(null);
  const [scrollTop, setScrollTop] = useState(0);
  const [viewport, setViewport] = useState(400);
  const frame = useRef(0);

  useLayoutEffect(() => {
    const el = scroller.current;
    if (!el) return;
    const ro = new ResizeObserver(() => setViewport(el.clientHeight));
    ro.observe(el);
    setViewport(el.clientHeight);
    return () => ro.disconnect();
  }, []);

  useLayoutEffect(() => {
    const el = scroller.current;
    if (!el) return;
    el.scrollTop = 0;
    setScrollTop(0);
  }, [scrollReset]);

  const onScroll = useCallback(() => {
    if (frame.current) return;
    frame.current = requestAnimationFrame(() => {
      frame.current = 0;
      if (scroller.current) setScrollTop(scroller.current.scrollTop);
    });
  }, []);

  // Enter in the search box moves the focus to the list (KEY-003).
  useEffect(() => {
    if (focusList > 0) scroller.current?.focus();
  }, [focusList]);

  const range = visibleRange(scrollTop, count, ROW_HEIGHT, viewport);

  // Keep the selection in view when it moves by keyboard.
  useLayoutEffect(() => {
    const el = scroller.current;
    if (!el || selected < 0) return;
    const top = scrollToShow(selected, el.scrollTop, count, ROW_HEIGHT, viewport);
    if (top !== null) {
      el.scrollTop = top;
      setScrollTop(top);
    }
  }, [reveal]);

  useEffect(() => {
    rowCache.ensure(range.first, range.last);
  }, [viewId, range.first, range.last]);

  // Keystroke-to-paint latency: once the typed search's visible rows are
  // rendered, the next frame is when they are on screen.
  useEffect(() => {
    if (pendingLatency.viewId !== viewId || viewId === 0) return;
    if (count > 0 && !rowCache.has(range.first, range.last)) return;
    const t0 = pendingLatency.t0;
    pendingLatency.viewId = 0;
    requestAnimationFrame(() => actions.setLatency(performance.now() - t0));
  });

  const rows = [];
  for (let i = range.first; i <= range.last; i++) {
    rows.push(
      <ResultRow
        key={i}
        index={i}
        row={rowCache.get(i)}
        top={range.offset + (i - range.first) * ROW_HEIGHT}
        selected={i === selected}
      />,
    );
  }

  let empty: string | null = null;
  if (count === 0) {
    if (!status || status.state === "empty" || (status.state === "indexing" && status.indexed === 0)) {
      empty = "Indexing your drives… results appear here in a moment.";
    } else if (viewId !== 0) {
      empty = "No results.";
    }
  }

  return (
    <div className="flex min-h-0 flex-1 flex-col bg-white dark:bg-neutral-900" role="grid" aria-rowcount={count}>
      <Header />
      <div ref={scroller} tabIndex={-1} onScroll={onScroll} data-results-scroller className="relative outline-none min-h-0 flex-1 overflow-y-auto overflow-x-hidden">
        <div style={{ height: range.scrollHeight }} className="relative">
          <div className="sticky top-0 overflow-hidden" style={{ height: viewport }}>
            {rows}
          </div>
        </div>
        {empty && (
          <div className="pointer-events-none absolute inset-0 flex items-center justify-center text-sm text-neutral-500">
            {empty}
          </div>
        )}
      </div>
    </div>
  );
}
