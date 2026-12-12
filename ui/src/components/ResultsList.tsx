import { useCallback, useEffect, useLayoutEffect, useRef, useState } from "react";
import type { Row } from "../api";
import {
  alignRight,
  cellText,
  type ColumnLayout,
  infoOf,
  moveColumn,
  resizeColumn,
  toggleColumn,
  valueColumns,
} from "../columns";
import { splitHighlights } from "../format";
import * as Sel from "../selection";
import { actions, pendingLatency, rowCache, useUi } from "../store";
import { scrollToShow, visibleRange } from "../virtual";

import { rowHeight } from "../appearance";

/** The grid template of the shown columns; the last one takes the rest. */
function template(columns: ColumnLayout[]): string {
  return columns.map((c, i) => (i === columns.length - 1 ? `minmax(${c.width}px,1fr)` : `${c.width}px`)).join(" ");
}

function totalWidth(columns: ColumnLayout[]): number {
  return columns.reduce((n, c) => n + c.width, 0);
}

/** The header: click sorts (Shift+click: secondary sort), drag the edge to
 * resize, drag a header to move it, right-click for the column menu. */
function Header({ onMenu }: { onMenu: (x: number, y: number, column: string) => void }) {
  const request = useUi((s) => s.request);
  const columns = useUi((s) => s.columns);
  const info = useUi((s) => s.columnInfo);
  const [dragging, setDragging] = useState<number | null>(null);

  const startResize = (e: React.MouseEvent, name: string, width: number) => {
    e.preventDefault();
    e.stopPropagation();
    const x0 = e.clientX;
    const move = (m: MouseEvent) => actions.setColumns(resizeColumn(useUi.getState().columns, name, width + m.clientX - x0));
    const up = () => {
      window.removeEventListener("mousemove", move);
      window.removeEventListener("mouseup", up);
    };
    window.addEventListener("mousemove", move);
    window.addEventListener("mouseup", up);
  };

  const mark = (name: string) => {
    if (request.sort === name || (request.sort === "dateModified" && name === "date-modified")) {
      return request.descending ? "▼" : "▲";
    }
    if (request.secondarySort === name) return request.secondaryDescending ? "▽" : "△";
    if (request.tertiarySort === name) return request.tertiaryDescending ? "▿" : "▵";
    return null;
  };

  return (
    <div
      role="row"
      className="grid h-6 shrink-0 select-none border-b border-neutral-300 bg-neutral-50 text-xs text-neutral-700 dark:border-neutral-700 dark:bg-neutral-800 dark:text-neutral-300"
      style={{ gridTemplateColumns: template(columns), minWidth: totalWidth(columns) }}
      onContextMenu={(e) => {
        e.preventDefault();
        onMenu(e.clientX, e.clientY, "");
      }}
    >
      {columns.map((c, i) => {
        const ci = infoOf(info, c.name);
        const m = mark(c.name);
        const sorted = request.sort === c.name;
        return (
          <div
            key={c.name}
            role="columnheader"
            aria-sort={sorted ? (request.descending ? "descending" : "ascending") : "none"}
            draggable
            onDragStart={(e) => {
              setDragging(i);
              e.dataTransfer.effectAllowed = "move";
            }}
            onDragOver={(e) => {
              if (dragging !== null) e.preventDefault();
            }}
            onDrop={(e) => {
              e.preventDefault();
              if (dragging !== null) actions.setColumns(moveColumn(useUi.getState().columns, dragging, i));
              setDragging(null);
            }}
            onDragEnd={() => setDragging(null)}
            onClick={(e) => actions.sortBy(c.name, e.shiftKey)}
            onContextMenu={(e) => {
              e.preventDefault();
              e.stopPropagation();
              onMenu(e.clientX, e.clientY, c.name);
            }}
            title={ci.available ? ci.title : `${ci.title} (not gathered yet)`}
            className={`relative flex cursor-default items-center gap-1 truncate border-r border-neutral-200 px-2 hover:bg-neutral-200 dark:border-neutral-700 dark:hover:bg-neutral-700 ${
              alignRight(ci.kind) ? "justify-end" : ""
            } ${dragging === i ? "opacity-50" : ""}`}
          >
            <span className="truncate">{ci.title}</span>
            {m && <span aria-hidden>{m}</span>}
            <span
              aria-hidden
              className="absolute right-0 top-0 h-full w-1.5 cursor-col-resize"
              onMouseDown={(e) => startResize(e, c.name, c.width)}
              onClick={(e) => e.stopPropagation()}
              onDoubleClick={(e) => {
                e.stopPropagation();
                actions.autoFit([c.name]);
              }}
            />
          </div>
        );
      })}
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

/** Starts dragging the selection out once the pressed mouse moves 5
 * pixels (ACT-014); `click` runs when it is released without moving. */
function watchDrag(x: number, y: number, click: () => void): void {
  const move = (m: MouseEvent) => {
    if ((m.buttons & 1) === 0) return done();
    if (Math.abs(m.clientX - x) + Math.abs(m.clientY - y) < 5) return;
    done();
    void actions.dragOut();
  };
  const up = () => {
    done();
    click();
  };
  const done = () => {
    window.removeEventListener("mousemove", move);
    window.removeEventListener("mouseup", up);
  };
  window.addEventListener("mousemove", move);
  window.addEventListener("mouseup", up);
}

/** The name being edited in place (F2): Enter renames, Escape cancels;
 * only the name without its extension is selected at first
 * (`rename_select_filepart_only`, ACT-008). */
function RenameBox({ name, folder }: { name: string; folder: boolean }) {
  const ref = useRef<HTMLInputElement>(null);
  const done = useRef(false);
  useLayoutEffect(() => {
    const el = ref.current;
    if (!el) return;
    el.focus();
    const dot = name.lastIndexOf(".");
    const stemOnly = useUi.getState().settings["rename_select_filepart_only"] !== "0";
    el.setSelectionRange(0, stemOnly && !folder && dot > 0 ? dot : name.length);
  }, [name, folder]);
  const finish = (commit: boolean) => {
    if (done.current) return;
    done.current = true;
    if (commit) void actions.commitRename(ref.current?.value ?? name);
    else actions.cancelRename();
  };
  return (
    <input
      ref={ref}
      defaultValue={name}
      aria-label="New name"
      className="min-w-0 flex-1 border border-blue-500 bg-white px-1 text-neutral-900 outline-none dark:bg-neutral-900 dark:text-neutral-100"
      onMouseDown={(e) => e.stopPropagation()}
      onDoubleClick={(e) => e.stopPropagation()}
      onKeyDown={(e) => {
        e.stopPropagation();
        if (e.key === "Enter") finish(true);
        else if (e.key === "Escape") finish(false);
      }}
      onBlur={() => finish(true)}
    />
  );
}

function ResultRow({
  row,
  index,
  top,
  selected,
  focused,
}: {
  row: Row | undefined;
  index: number;
  top: number;
  selected: boolean;
  focused: boolean;
}) {
  const columns = useUi((s) => s.columns);
  const info = useUi((s) => s.columnInfo);
  const display = useUi((s) => s.display);
  const values = valueColumns(columns);
  const renaming = useUi((s) => s.renaming === index);
  const mouseover = useUi((s) => s.settings["show_mouseover"] !== "0");
  const alternate = useUi((s) => s.settings["alternate_row_color"] === "1");
  const look = { mouseover, alternate };
  return (
    <div
      role="row"
      aria-rowindex={index + 1}
      aria-selected={selected}
      className={`absolute left-0 right-0 grid cursor-default items-center text-(length:--gf-row-font) ${
        selected
          ? "bg-(--gf-accent) text-white"
          : `text-neutral-900 dark:text-neutral-100 ${look.mouseover ? "hover:bg-blue-50 dark:hover:bg-neutral-800" : ""} ${
              look.alternate && index % 2 === 1 ? "bg-neutral-100/70 dark:bg-neutral-800/50" : ""
            }`
      } ${focused ? "outline outline-1 -outline-offset-1 outline-blue-400" : ""}`}
      style={{ top, height: rowHeight(), gridTemplateColumns: template(columns), minWidth: totalWidth(columns) }}
      onMouseDown={(e) => {
        if (renaming) return;
        if (e.button === 0) {
          const ctrl = e.ctrlKey || e.metaKey;
          const inSelection = Sel.contains(useUi.getState().selection, index);
          // A press on a selected row keeps the selection, so it can be
          // dragged out (ACT-014); a click without moving selects the row.
          if (!(inSelection && !ctrl && !e.shiftKey)) {
            actions.select(index, false, e.shiftKey ? (ctrl ? "extendKeep" : "extend") : ctrl ? "toggle" : "single");
          }
          watchDrag(e.clientX, e.clientY, () => {
            if (inSelection && !ctrl && !e.shiftKey) actions.select(index, false);
          });
        } else if (e.button === 2 && !Sel.contains(useUi.getState().selection, index)) {
          actions.select(index, false);
        }
      }}
      onClick={(e) => {
        // Single-click open (OPTS-005, `single_click_open`).
        if (e.button !== 0 || e.ctrlKey || e.metaKey || e.shiftKey || renaming) return;
        if (useUi.getState().settings["single_click_open"] === "1") void actions.openSelection(false);
      }}
      onDoubleClick={(e) => {
        // Double-click in the path column opens the path (ACT-002,
        // `double_click_path2`).
        if (useUi.getState().settings["single_click_open"] === "1") return;
        const cell = (e.target as HTMLElement).closest("[data-column]");
        const inPath = cell?.getAttribute("data-column") === "path" && useUi.getState().settings["double_click_path2"] !== "0";
        void actions.open(index, inPath);
      }}
      onContextMenu={(e) => {
        e.preventDefault();
        if (useUi.getState().settings["allow_context_menu"] === "0") actions.openMenu({ x: e.clientX, y: e.clientY, row: index });
        else void actions.shellMenu(index, null, e.shiftKey);
      }}
    >
      {row ? (
        columns.map((c) => {
          const ci = infoOf(info, c.name);
          if (c.name === "name") {
            return (
              <div key={c.name} data-column="name" className="flex min-w-0 items-center gap-1.5 px-2">
                {row.folder ? <FolderIcon /> : <FileIcon />}
                {renaming ? (
                  <RenameBox name={row.name} folder={row.folder} />
                ) : (
                  <span className="truncate" title={row.name}>
                    <Highlighted text={row.name} ranges={row.nameHighlights} />
                  </span>
                )}
              </div>
            );
          }
          if (c.name === "path") {
            return (
              <div
                key={c.name}
                data-column="path"
                className={`truncate px-2 ${selected ? "" : "text-neutral-600 dark:text-neutral-400"}`}
                title={row.path}
              >
                <Highlighted text={row.path} ranges={row.pathHighlights} />
              </div>
            );
          }
          const text = cellText(row, c.name, ci.kind, values, display);
          return (
            <div
              key={c.name}
              data-column={c.name}
              className={`truncate px-2 tabular-nums ${alignRight(ci.kind) ? "text-right" : ""}`}
              title={text}
            >
              {text}
            </div>
          );
        })
      ) : (
        <div className="mx-2 h-2 rounded bg-neutral-100 dark:bg-neutral-800" style={{ gridColumn: `1 / span ${columns.length}` }} />
      )}
    </div>
  );
}

/** Right-click on the header: the core columns, More Columns..., auto-fit,
 * Search <column>... (COL-004, COL-005). */
function HeaderMenu({ x, y, column, close }: { x: number; y: number; column: string; close: () => void }) {
  const columns = useUi((s) => s.columns);
  const info = useUi((s) => s.columnInfo);
  const ref = useRef<HTMLDivElement>(null);
  useEffect(() => {
    const down = (e: MouseEvent) => {
      if (!ref.current?.contains(e.target as Node)) close();
    };
    window.addEventListener("mousedown", down);
    return () => window.removeEventListener("mousedown", down);
  }, [close]);
  const core = info.filter((c) => c.core);
  const item = (label: string, run: () => void, checked?: boolean, keys?: string) => (
    <button
      key={label}
      type="button"
      role={checked === undefined ? "menuitem" : "menuitemcheckbox"}
      aria-checked={checked}
      className="flex w-full items-center gap-2 px-3 py-0.5 text-left hover:bg-blue-600 hover:text-white"
      onClick={() => {
        close();
        run();
      }}
    >
      <span className="w-3">{checked ? "✓" : ""}</span>
      <span className="flex-1">{label}</span>
      <span className="opacity-60">{keys}</span>
    </button>
  );
  const title = column ? infoOf(info, column).title : "";
  return (
    <div
      ref={ref}
      role="menu"
      className="fixed z-30 w-60 rounded border border-neutral-300 bg-white py-1 text-[13px] shadow-lg dark:border-neutral-600 dark:bg-neutral-800 dark:text-neutral-100"
      style={{ left: Math.min(x, window.innerWidth - 250), top: Math.min(y, window.innerHeight - 420) }}
    >
      {core.map((c) =>
        item(
          c.title,
          () => actions.setColumns(toggleColumn(columns, c.name)),
          columns.some((x) => x.name === c.name),
        ),
      )}
      <div className="my-1 border-t border-neutral-200 dark:border-neutral-700" />
      {item("More Columns...", () => actions.openDialog({ kind: "addColumns" }))}
      {item("Size Columns to Fit", () => actions.autoFit(columns.map((c) => c.name)), undefined, "Ctrl++")}
      {column && column !== "name" && item(`Remove ${title}`, () => actions.setColumns(toggleColumn(columns, column)))}
      {column && item(`Search ${title}...`, () => actions.searchColumn(column))}
      <div className="my-1 border-t border-neutral-200 dark:border-neutral-700" />
      {item("Mix Files and Folders", () => actions.setSortMix(!useUi.getState().request.sortMix), useUi.getState().request.sortMix)}
      {item("Clear Secondary Sort", () => actions.clearSecondarySort())}
    </div>
  );
}

/** The results: a fixed-row-height virtualized list (ARCHITECTURE 9). */
export function ResultsList() {
  const viewId = useUi((s) => s.viewId);
  // Hide results when the search is empty (OPTS-005).
  const count = useUi((s) =>
    s.settings["hide_empty_search_results"] === "1" && s.request.text.trim() === "" && s.request.filter === "" ? 0 : s.count,
  );
  const selected = useUi((s) => s.selected);
  const selection = useUi((s) => s.selection);
  const scrollReset = useUi((s) => s.scrollReset);
  const reveal = useUi((s) => s.reveal);
  useUi((s) => s.rowsVersion);
  const status = useUi((s) => s.status);
  const focusList = useUi((s) => s.focusList);
  const [menu, setMenu] = useState<{ x: number; y: number; column: string } | null>(null);
  const closeMenu = useCallback(() => setMenu(null), []);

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

  const range = visibleRange(scrollTop, count, rowHeight(), viewport);

  // Keep the focused row in view when it moves by keyboard.
  useLayoutEffect(() => {
    const el = scroller.current;
    if (!el || selected < 0) return;
    const top = scrollToShow(selected, el.scrollTop, count, rowHeight(), viewport);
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
        top={range.offset + (i - range.first) * rowHeight()}
        selected={Sel.contains(selection, i)}
        focused={i === selected && Sel.count(selection) > 1}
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
    <div className="flex min-h-0 flex-1 flex-col overflow-x-auto bg-white dark:bg-neutral-900" role="grid" aria-rowcount={count} aria-multiselectable>
      <Header onMenu={(x, y, column) => setMenu({ x, y, column })} />
      <div
        ref={scroller}
        tabIndex={-1}
        onScroll={onScroll}
        data-results-scroller
        className="relative min-h-0 flex-1 overflow-y-auto overflow-x-hidden outline-none"
      >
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
      {menu && <HeaderMenu x={menu.x} y={menu.y} column={menu.column} close={closeMenu} />}
    </div>
  );
}
