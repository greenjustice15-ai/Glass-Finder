// The dialogs of M3.3: Organize Filters, Add/Organize Bookmarks, search and
// run history, history options, Advanced Search and Set Run Count.

import { useEffect, useState } from "react";
import {
  api,
  type AdvancedFields,
  type Bookmark,
  type Filter,
  type MatchFlags,
  type PlannedRename,
  type RenameRule,
  type RunHistoryItem,
  type SearchHistoryItem,
  type SortKey,
} from "../api";
import { formatCount, formatDate } from "../format";
import { toggleColumn } from "../columns";
import { shortcutOf } from "../keys";
import { bindings, COMMANDS, setKeys, usersOf } from "../keymap";
import { actions, flagsOf, NO_FLAGS, OPTION_KEYS, OPTION_LABELS, useUi } from "../store";
import { Button, Check, Dialog, Field, Select } from "./Dialog";
import { Options } from "./Options";
import { FileListEditor } from "./FileListEditor";
import { IndexJournal } from "./IndexJournal";

function FlagChecks({ flags, onChange }: { flags: MatchFlags; onChange: (f: MatchFlags) => void }) {
  return (
    <div className="grid grid-cols-3 gap-1">
      {OPTION_KEYS.map((k) => (
        <Check key={k} label={OPTION_LABELS[k]} checked={flags[k]} onChange={(v) => onChange({ ...flags, [k]: v })} />
      ))}
    </div>
  );
}

/** A text box that records the next key combination typed into it. */
function ShortcutField({ value, onChange }: { value: string; onChange: (v: string) => void }) {
  return (
    <Field
      label="Keyboard shortcut (type it; Backspace clears)"
      value={value}
      onChange={() => {}}
      onKeyDown={(e) => {
        if (e.key === "Tab" || e.key === "Escape") return;
        e.preventDefault();
        if (e.key === "Backspace" || e.key === "Delete") onChange("");
        else {
          const s = shortcutOf(e);
          if (s !== "") onChange(s);
        }
      }}
    />
  );
}

/** A list on the left, the selected item's fields on the right, with Add,
 * Remove, Move Up and Move Down. */
function ListEditor<T extends { name: string }>({
  items,
  setItems,
  make,
  render,
  label,
}: {
  items: T[];
  setItems: (items: T[]) => void;
  make: () => T;
  render: (item: T, set: (item: T) => void) => React.ReactNode;
  label: (item: T) => string;
}) {
  const [at, setAt] = useState(items.length > 0 ? 0 : -1);
  const move = (d: number) => {
    const to = at + d;
    if (at < 0 || to < 0 || to >= items.length) return;
    const next = [...items];
    [next[at], next[to]] = [next[to]!, next[at]!];
    setItems(next);
    setAt(to);
  };
  const current = items[at];
  return (
    <div className="flex gap-3">
      <div className="flex w-44 shrink-0 flex-col gap-2">
        <div className="h-72 overflow-auto rounded border border-neutral-300 bg-white dark:border-neutral-600 dark:bg-neutral-900" role="listbox">
          {items.map((it, i) => (
            <div
              key={i}
              role="option"
              aria-selected={i === at}
              onMouseDown={() => setAt(i)}
              className={`cursor-default truncate px-2 py-0.5 ${i === at ? "bg-blue-600 text-white" : ""}`}
            >
              {label(it) || "(no name)"}
            </div>
          ))}
        </div>
        <div className="grid grid-cols-2 gap-1">
          <Button
            onClick={() => {
              setItems([...items, make()]);
              setAt(items.length);
            }}
          >
            Add
          </Button>
          <Button
            disabled={at < 0}
            onClick={() => {
              setItems(items.filter((_, i) => i !== at));
              setAt(Math.min(at, items.length - 2));
            }}
          >
            Remove
          </Button>
          <Button disabled={at <= 0} onClick={() => move(-1)}>
            Up
          </Button>
          <Button disabled={at < 0 || at >= items.length - 1} onClick={() => move(1)}>
            Down
          </Button>
        </div>
      </div>
      <div className="flex min-w-0 flex-1 flex-col gap-2">
        {current ? render(current, (v) => setItems(items.map((x, i) => (i === at ? v : x)))) : <span>Nothing selected.</span>}
      </div>
    </div>
  );
}

function OrganizeFilters() {
  const lists = useUi((s) => s.lists);
  const [filters, setFilters] = useState<Filter[]>(lists.filters);
  return (
    <Dialog
      title="Organize Filters"
      width={720}
      footer={
        <>
          <Button title="Restore the default filters" onClick={() => setFilters([])}>
            Restore Defaults
          </Button>
          <Button
            primary
            onClick={() => {
              void actions.saveLists({ filters });
              actions.openDialog(null);
            }}
          >
            OK
          </Button>
        </>
      }
    >
      {filters.length === 0 ? (
        <p>The default filters are restored when you press OK.</p>
      ) : (
        <ListEditor
          items={filters}
          setItems={setFilters}
          label={(f) => f.name}
          make={() => ({ name: "New Filter", search: "", flags: NO_FLAGS, macroName: "", key: "" })}
          render={(f, set) => (
            <>
              <Field label="Name" value={f.name} onChange={(name) => set({ ...f, name })} />
              <Field label="Search" value={f.search} onChange={(search) => set({ ...f, search })} />
              <FlagChecks flags={f.flags} onChange={(flags) => set({ ...f, flags })} />
              <Field label="Macro" value={f.macroName} onChange={(macroName) => set({ ...f, macroName })} />
              <ShortcutField value={f.key} onChange={(key) => set({ ...f, key })} />
            </>
          )}
        />
      )}
    </Dialog>
  );
}

const SORTS: { value: SortKey | ""; label: string }[] = [
  { value: "", label: "(keep current)" },
  { value: "name", label: "Name" },
  { value: "path", label: "Path" },
  { value: "size", label: "Size" },
  { value: "dateModified", label: "Date Modified" },
];

function BookmarkFields({ b, set }: { b: Bookmark; set: (b: Bookmark) => void }) {
  const filters = useUi((s) => s.lists.filters);
  return (
    <>
      <Field label="Name" value={b.name} onChange={(name) => set({ ...b, name })} />
      <Field label="Folder" value={b.folder} onChange={(folder) => set({ ...b, folder })} />
      <Field label="Search" value={b.search} onChange={(search) => set({ ...b, search })} />
      <FlagChecks flags={b.flags} onChange={(flags) => set({ ...b, flags })} />
      <div className="grid grid-cols-3 gap-2">
        <Select
          label="Filter"
          value={b.filter}
          options={[{ value: "", label: "(none)" }, ...filters.map((f) => ({ value: f.name, label: f.name }))]}
          onChange={(filter) => set({ ...b, filter })}
        />
        <Select label="Sort" value={b.sort} options={SORTS} onChange={(sort) => set({ ...b, sort })} />
        <div className="flex items-end pb-1">
          <Check label="Descending" checked={b.descending} onChange={(descending) => set({ ...b, descending })} />
        </div>
      </div>
      <Field label="Macro" value={b.macroName} onChange={(macroName) => set({ ...b, macroName })} />
      <ShortcutField value={b.key} onChange={(key) => set({ ...b, key })} />
    </>
  );
}

function currentAsBookmark(): Bookmark {
  const r = useUi.getState().request;
  return {
    name: r.text,
    folder: "",
    search: r.text,
    flags: flagsOf(r),
    filter: r.filter,
    sort: r.sort,
    descending: r.descending,
    macroName: "",
    key: "",
  };
}

function AddBookmark() {
  const [b, setB] = useState<Bookmark>(currentAsBookmark);
  const bookmarks = useUi((s) => s.lists.bookmarks);
  return (
    <Dialog
      title="Add to Bookmarks"
      footer={
        <Button
          primary
          disabled={b.name.trim() === ""}
          onClick={() => {
            const rest = bookmarks.filter((x) => x.name !== b.name);
            void actions.saveLists({ bookmarks: [...rest, b] });
            actions.openDialog(null);
          }}
        >
          OK
        </Button>
      }
    >
      <div className="flex flex-col gap-2">
        <BookmarkFields b={b} set={setB} />
      </div>
    </Dialog>
  );
}

function OrganizeBookmarks() {
  const lists = useUi((s) => s.lists);
  const [bookmarks, setBookmarks] = useState<Bookmark[]>(lists.bookmarks);
  return (
    <Dialog
      title="Organize Bookmarks"
      width={720}
      footer={
        <Button
          primary
          onClick={() => {
            void actions.saveLists({ bookmarks });
            actions.openDialog(null);
          }}
        >
          OK
        </Button>
      }
    >
      <ListEditor
        items={bookmarks}
        setItems={setBookmarks}
        label={(b) => (b.folder ? `${b.folder} / ${b.name}` : b.name)}
        make={() => ({ ...currentAsBookmark(), name: "New Bookmark" })}
        render={(b, set) => <BookmarkFields b={b} set={set} />}
      />
    </Dialog>
  );
}

function SearchHistory() {
  const [order, setOrder] = useState<"search" | "count" | "date">("date");
  const [items, setItems] = useState<SearchHistoryItem[]>([]);
  const [filter, setFilter] = useState("");
  useEffect(() => {
    void api.getSearchHistory(order).then(setItems, () => setItems([]));
  }, [order]);
  const shown = items.filter((i) => i.search.toLowerCase().includes(filter.toLowerCase()));
  const head = (key: typeof order, label: string) => (
    <th className="cursor-default px-2 text-left font-normal hover:bg-neutral-200 dark:hover:bg-neutral-700" onClick={() => setOrder(key)}>
      {label}
      {order === key ? " ▼" : ""}
    </th>
  );
  return (
    <Dialog
      title="Search History"
      width={640}
      footer={
        <Button
          onClick={() => {
            void api.clearSearchHistory().then(() => setItems([]));
          }}
        >
          Clear Now
        </Button>
      }
    >
      <div className="flex flex-col gap-2">
        <Field label="Show" value={filter} onChange={setFilter} placeholder="Type to narrow the list" />
        <div className="h-80 overflow-auto rounded border border-neutral-300 bg-white dark:border-neutral-600 dark:bg-neutral-900">
          <table className="w-full table-fixed">
            <thead className="sticky top-0 bg-neutral-100 dark:bg-neutral-800">
              <tr>
                {head("search", "Search")}
                {head("count", "Count")}
                {head("date", "Last Search")}
              </tr>
            </thead>
            <tbody>
              {shown.map((i) => (
                <tr
                  key={i.search}
                  className="cursor-default hover:bg-blue-600 hover:text-white"
                  onDoubleClick={() => {
                    actions.openDialog(null);
                    actions.takeSuggestion(i.search);
                  }}
                >
                  <td className="truncate px-2">{i.search}</td>
                  <td className="px-2 tabular-nums">{formatCount(i.count)}</td>
                  <td className="px-2 tabular-nums">{formatDate(i.date)}</td>
                </tr>
              ))}
            </tbody>
          </table>
          {items.length === 0 && <p className="p-2 text-neutral-500">No searches recorded. Search history is off by default (Tools › History options).</p>}
        </div>
      </div>
    </Dialog>
  );
}

function RunHistory() {
  const [items, setItems] = useState<RunHistoryItem[]>([]);
  useEffect(() => {
    void api.getRunHistory().then(setItems, () => setItems([]));
  }, []);
  return (
    <Dialog
      title="Run History"
      width={720}
      footer={
        <Button onClick={() => void api.clearRunHistory().then(() => setItems([]))}>Clear Now</Button>
      }
    >
      <div className="h-80 overflow-auto rounded border border-neutral-300 bg-white dark:border-neutral-600 dark:bg-neutral-900">
        <table className="w-full table-fixed">
          <thead className="sticky top-0 bg-neutral-100 dark:bg-neutral-800">
            <tr>
              <th className="px-2 text-left font-normal">Path</th>
              <th className="w-20 px-2 text-left font-normal">Run Count</th>
              <th className="w-40 px-2 text-left font-normal">Date Run</th>
            </tr>
          </thead>
          <tbody>
            {items.map((i) => (
              <tr key={i.path}>
                <td className="truncate px-2" title={i.path}>
                  {i.path}
                </td>
                <td className="px-2 tabular-nums">{formatCount(i.count)}</td>
                <td className="px-2 tabular-nums">{i.date > 0 ? formatDate(i.date) : ""}</td>
              </tr>
            ))}
          </tbody>
        </table>
        {items.length === 0 && <p className="p-2 text-neutral-500">Nothing opened yet.</p>}
      </div>
    </Dialog>
  );
}

function HistoryOptions() {
  const settings = useUi((s) => s.settings);
  const [v, setV] = useState<Record<string, string>>(settings);
  const flag = (k: string) => v[k] === "1";
  const setFlag = (k: string, on: boolean) => setV({ ...v, [k]: on ? "1" : "0" });
  const days = (prefix: string) => (
    <div className="ml-5 flex items-center gap-2">
      <Check label="Keep forever" checked={flag(`${prefix}_keep_forever`)} onChange={(on) => setFlag(`${prefix}_keep_forever`, on)} />
      <span>or keep</span>
      <input
        className="h-7 w-16 rounded border border-neutral-300 bg-white px-1 dark:border-neutral-600 dark:bg-neutral-900"
        disabled={flag(`${prefix}_keep_forever`)}
        value={v[`${prefix}_days_to_keep`] ?? ""}
        onChange={(e) => setV({ ...v, [`${prefix}_days_to_keep`]: e.target.value.replace(/\D/g, "") })}
      />
      <span>days</span>
    </div>
  );
  return (
    <Dialog
      title="History"
      footer={
        <Button
          primary
          onClick={() => {
            void actions.saveSettings(v);
            actions.openDialog(null);
          }}
        >
          OK
        </Button>
      }
    >
      <div className="flex flex-col gap-2">
        <Check label="Enable search history" checked={flag("search_history_enabled")} onChange={(on) => setFlag("search_history_enabled", on)} />
        {days("search_history")}
        <Check
          label="Always show search suggestions"
          checked={flag("search_history_always_suggest")}
          onChange={(on) => setFlag("search_history_always_suggest", on)}
        />
        <Check label="Enable run history" checked={flag("run_history_enabled")} onChange={(on) => setFlag("run_history_enabled", on)} />
        {days("run_history")}
        <Check label="Highlight search terms" checked={flag("highlight_search_terms")} onChange={(on) => setFlag("highlight_search_terms", on)} />
        <Check label="Highlight filename only" checked={flag("highlight_filename_only")} onChange={(on) => setFlag("highlight_filename_only", on)} />
      </div>
    </Dialog>
  );
}

const NO_ADVANCED: AdvancedFields = {
  allWords: "",
  anyWords: "",
  noneWords: "",
  phrase: "",
  matchCase: false,
  wholeWords: false,
  diacritics: false,
  regex: false,
  folder: "",
  subfolders: true,
  filter: "",
  extensions: "",
  content: "",
  contentCase: false,
  contentWholeWords: false,
  size: "any",
  sizeValue: "",
  sizeValue2: "",
  dateField: "modified",
  date: "",
  attributes: "",
  notAttributes: "",
};

function AdvancedSearch() {
  const filters = useUi((s) => s.lists.filters);
  const [a, setA] = useState<AdvancedFields>(NO_ADVANCED);
  const [preview, setPreview] = useState("");
  useEffect(() => {
    void api.advancedSearchText(a).then(setPreview, () => setPreview(""));
  }, [a]);
  const text = (k: keyof AdvancedFields, label: string, placeholder?: string) => (
    <Field label={label} value={String(a[k])} placeholder={placeholder} onChange={(v) => setA({ ...a, [k]: v })} />
  );
  const check = (k: keyof AdvancedFields, label: string) => (
    <Check label={label} checked={Boolean(a[k])} onChange={(v) => setA({ ...a, [k]: v })} />
  );
  return (
    <Dialog
      title="Advanced Search"
      width={640}
      footer={
        <Button
          primary
          onClick={() => {
            actions.openDialog(null);
            actions.takeSuggestion(preview);
          }}
        >
          OK
        </Button>
      }
    >
      <div className="flex flex-col gap-2">
        {text("allWords", "Search for files and folders containing all of these words")}
        {text("anyWords", "Any of these words")}
        {text("noneWords", "None of these words")}
        {text("phrase", "This exact phrase")}
        <div className="flex flex-wrap gap-3">
          {check("matchCase", "Match case")}
          {check("wholeWords", "Match whole words")}
          {check("diacritics", "Match diacritics")}
          {check("regex", "Enable regex")}
        </div>
        {text("folder", "In the folder", "C:\\Users")}
        {check("subfolders", "Include subfolders")}
        <div className="grid grid-cols-2 gap-2">
          <Select
            label="File type"
            value={a.filter}
            options={[{ value: "", label: "(any)" }, ...filters.filter((f) => f.search !== "").map((f) => ({ value: f.name, label: f.name }))]}
            onChange={(filter) => setA({ ...a, filter })}
          />
          {text("extensions", "Or these extensions", "jpg;png")}
        </div>
        {text("content", "Files containing the text")}
        <div className="flex gap-3">
          {check("contentCase", "Match case")}
          {check("contentWholeWords", "Match whole words")}
        </div>
        <div className="grid grid-cols-3 gap-2">
          <Select
            label="Size"
            value={a.size}
            options={[
              { value: "any", label: "Any" },
              { value: "is", label: "Is" },
              { value: "lessThan", label: "Less than" },
              { value: "moreThan", label: "More than" },
              { value: "between", label: "Between" },
            ]}
            onChange={(size) => setA({ ...a, size })}
          />
          {text("sizeValue", "Size", "1mb")}
          {a.size === "between" ? text("sizeValue2", "and", "10mb") : <span />}
        </div>
        <div className="grid grid-cols-3 gap-2">
          <Select
            label="Date"
            value={a.dateField}
            options={[
              { value: "modified", label: "Date modified" },
              { value: "created", label: "Date created" },
              { value: "accessed", label: "Date accessed" },
              { value: "run", label: "Date run" },
            ]}
            onChange={(dateField) => setA({ ...a, dateField })}
          />
          <div className="col-span-2">{text("date", "Is", "today, lastweek, 2024, 1/2024..3/2024")}</div>
        </div>
        <div className="grid grid-cols-2 gap-2">
          {text("attributes", "Attributes set", "RHSA")}
          {text("notAttributes", "Attributes not set", "H")}
        </div>
        <div className="rounded border border-neutral-300 bg-white p-2 font-mono text-xs dark:border-neutral-600 dark:bg-neutral-900" aria-label="Search text">
          {preview || "\u00a0"}
        </div>
      </div>
    </Dialog>
  );
}

function SetRunCount({ row, count }: { row: number; count: number }) {
  const [value, setValue] = useState(String(count));
  const viewId = useUi((s) => s.viewId);
  const ok = () => {
    const n = Number.parseInt(value, 10);
    if (Number.isNaN(n) || n < 0) return;
    void api
      .setRunCount(viewId, row, n)
      .then(() => actions.search(), (e: unknown) => useUi.setState({ message: String(e) }));
    actions.openDialog(null);
  };
  return (
    <Dialog title="Set Run Count" width={320} footer={<Button primary onClick={ok}>OK</Button>}>
      <Field
        label="Run count (0 removes the file from the run history)"
        value={value}
        onChange={(v) => setValue(v.replace(/\D/g, ""))}
        onKeyDown={(e) => {
          if (e.key === "Enter") ok();
        }}
      />
    </Dialog>
  );
}

/** More Columns (COL-003): every property; the ones without values yet
 * only with "Show properties not gathered yet". */
function AddColumns() {
  const info = useUi((s) => s.columnInfo);
  const columns = useUi((s) => s.columns);
  const [filter, setFilter] = useState("");
  const [advanced, setAdvanced] = useState(false);
  const f = filter.toLowerCase();
  const shown = info.filter(
    (c) => (advanced || c.available || c.core) && (f === "" || c.title.toLowerCase().includes(f) || c.name.includes(f)),
  );
  return (
    <Dialog title="Columns" width={420}>
      <div className="flex flex-col gap-2">
        <Field label="Search" value={filter} onChange={setFilter} placeholder="Type to narrow the list" />
        <Check label="Show properties not gathered yet" checked={advanced} onChange={setAdvanced} />
        <div className="h-80 overflow-auto rounded border border-neutral-300 bg-white p-1 dark:border-neutral-600 dark:bg-neutral-900">
          {shown.map((c) => (
            <Check
              key={c.name}
              label={c.available ? c.title : `${c.title} (not gathered yet)`}
              checked={columns.some((x) => x.name === c.name)}
              onChange={() => actions.setColumns(toggleColumn(useUi.getState().columns, c.name))}
            />
          ))}
        </div>
      </div>
    </Dialog>
  );
}

/** Tools > Keyboard Shortcuts (PARITY section 4): each command's keys,
 * changeable; a key another command uses is taken from it. */
export function KeymapEditor() {
  const keymap = useUi((s) => s.keymap);
  const [filter, setFilter] = useState("");
  const [at, setAt] = useState(COMMANDS[0]!.id);
  const current = bindings(keymap);
  const f = filter.toLowerCase();
  const shown = COMMANDS.filter((c) => f === "" || c.label.toLowerCase().includes(f) || (current.get(c.id) ?? []).join(" ").toLowerCase().includes(f));
  const cmd = COMMANDS.find((c) => c.id === at)!;
  const keys = current.get(at) ?? [];
  const [typed, setTyped] = useState("");
  const others = typed === "" ? [] : usersOf(typed, keymap).filter((id) => id !== at);
  const add = () => {
    if (typed === "") return;
    let next = keymap;
    for (const id of others) next = setKeys(next, id, (current.get(id) ?? []).filter((k) => k !== typed));
    actions.setKeymap(setKeys(next, at, [...keys.filter((k) => k !== typed), typed]));
    setTyped("");
  };
  return (
    <>
      <div className="flex flex-col gap-2">
        <Field label="Show commands containing" value={filter} onChange={setFilter} />
        <div className="h-64 overflow-auto rounded border border-neutral-300 bg-white dark:border-neutral-600 dark:bg-neutral-900" role="listbox">
          {shown.map((c) => (
            <div
              key={c.id}
              role="option"
              aria-selected={c.id === at}
              onClick={() => setAt(c.id)}
              className={`flex cursor-default justify-between px-2 py-0.5 text-[13px] ${c.id === at ? "bg-blue-600 text-white" : ""}`}
            >
              <span>{c.label}</span>
              <span className="opacity-70">{(current.get(c.id) ?? []).join(", ")}</span>
            </div>
          ))}
        </div>
        <div className="text-[13px]">
          {cmd.label}: {keys.length === 0 ? "no shortcut" : keys.join(", ")}
        </div>
        <div className="flex items-end gap-2">
          <div className="flex-1">
            <ShortcutField value={typed} onChange={setTyped} />
          </div>
          <Button onClick={add} disabled={typed === ""}>Add</Button>
          <Button onClick={() => actions.setKeymap(setKeys(keymap, at, []))} disabled={keys.length === 0}>Remove All</Button>
          <Button onClick={() => actions.setKeymap(setKeys(keymap, at, cmd.keys))}>Default</Button>
        </div>
        {others.length > 0 && (
          <div className="text-xs text-amber-700 dark:text-amber-400">
            {typed} is used by {others.map((id) => COMMANDS.find((c) => c.id === id)?.label ?? id).join(", ")}; Add takes it from there.
          </div>
        )}
        <div className="flex justify-end">
          <Button onClick={() => actions.setKeymap({})}>Reset All</Button>
        </div>
      </div>
    </>
  );
}

function KeyboardShortcuts() {
  return (
    <Dialog title="Keyboard Shortcuts" width={560}>
      <KeymapEditor />
    </Dialog>
  );
}

type RenameMode = RenameRule["mode"];

/** Advanced Rename (ACT-009, ACT-010): a rule for the selected items with
 * a preview of every new name and its problem. */
function AdvancedRename() {
  const viewId = useUi((s) => s.viewId);
  const [ranges] = useState(() => actions.ranges());
  const [mode, setMode] = useState<RenameMode>("format");
  const [a, setA] = useState("*");
  const [b, setB] = useState("%1");
  const [matchCase, setMatchCase] = useState(false);
  const [textCase, setTextCase] = useState<"upper" | "lower" | "title">("title");
  const [num, setNum] = useState({ start: "1", step: "1", digits: "2", keepExtension: true });
  const [list, setList] = useState<string | null>(null);
  const [preview, setPreview] = useState<PlannedRename[]>([]);
  const [error, setError] = useState("");

  const rule = (): RenameRule => {
    switch (mode) {
      case "format":
        return { mode, old: a, new: b };
      case "replace":
        return { mode, find: a, replace: b, matchCase };
      case "regex":
        return { mode, pattern: a, replace: b, matchCase };
      case "case":
        return { mode, case: textCase };
      case "number":
        return {
          mode,
          before: a,
          after: b,
          start: Number(num.start) || 0,
          step: Number(num.step) || 1,
          digits: Math.min(12, Number(num.digits) || 1),
          keepExtension: num.keepExtension,
        };
      case "list":
        return { mode, names: (list ?? "").split("\n") };
    }
  };

  // The names as they are, for Edit All Names.
  useEffect(() => {
    void api.renamePreview(viewId, ranges, { mode: "case", case: "title" }).then(
      (p) => setList((l) => l ?? p.map((x) => x.from.slice(x.from.lastIndexOf("\\") + 1)).join("\n")),
      () => {},
    );
  }, [viewId, ranges]);

  const key = JSON.stringify([mode, a, b, matchCase, textCase, num, mode === "list" ? list : ""]);
  useEffect(() => {
    const t = window.setTimeout(() => {
      api.renamePreview(viewId, ranges, rule()).then(
        (p) => {
          setPreview(p);
          setError("");
        },
        (e: unknown) => setError(String(e)),
      );
    }, 120);
    return () => window.clearTimeout(t);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [key, viewId, ranges]);

  const problems = preview.filter((p) => p.problem).length;
  const ok = () => {
    if (problems > 0 || error) return;
    actions.openDialog(null);
    void actions.fileAction(() => api.renameMany(viewId, ranges, rule()));
  };
  const labels: Record<RenameMode, [string, string]> = {
    format: ["Old format (* and ? capture)", "New format (%1 to %9 put them back)"],
    replace: ["Find", "Replace with"],
    regex: ["Regular expression", "Replace with ($1, ${name})"],
    case: ["", ""],
    number: ["Before the number", "After the number"],
    list: ["", ""],
  };
  return (
    <Dialog
      title={`Advanced Rename (${preview.length} items)`}
      width={720}
      footer={
        <Button primary onClick={ok} disabled={problems > 0 || error !== ""}>
          Rename
        </Button>
      }
    >
      <div className="flex flex-col gap-2">
        <Select<RenameMode>
          label="Mode"
          value={mode}
          onChange={setMode}
          options={[
            { value: "format", label: "Old and new format" },
            { value: "replace", label: "Find and replace" },
            { value: "regex", label: "Regular expression" },
            { value: "case", label: "Change case" },
            { value: "number", label: "Number" },
            { value: "list", label: "Edit all names" },
          ]}
        />
        {(mode === "format" || mode === "replace" || mode === "regex" || mode === "number") && (
          <div className="grid grid-cols-2 gap-2">
            <Field label={labels[mode][0]} value={a} onChange={setA} />
            <Field label={labels[mode][1]} value={b} onChange={setB} />
          </div>
        )}
        {(mode === "replace" || mode === "regex") && <Check label="Match case" checked={matchCase} onChange={setMatchCase} />}
        {mode === "case" && (
          <Select<"upper" | "lower" | "title">
            label="Case"
            value={textCase}
            onChange={setTextCase}
            options={[
              { value: "title", label: "Title Case" },
              { value: "upper", label: "UPPER CASE" },
              { value: "lower", label: "lower case" },
            ]}
          />
        )}
        {mode === "number" && (
          <div className="grid grid-cols-4 items-end gap-2">
            <Field label="Start" value={num.start} onChange={(v) => setNum({ ...num, start: v })} />
            <Field label="Step" value={num.step} onChange={(v) => setNum({ ...num, step: v })} />
            <Field label="Digits" value={num.digits} onChange={(v) => setNum({ ...num, digits: v })} />
            <Check label="Keep extension" checked={num.keepExtension} onChange={(v) => setNum({ ...num, keepExtension: v })} />
          </div>
        )}
        {mode === "list" && (
          <textarea
            aria-label="New names, one per line"
            className="h-40 rounded border border-neutral-300 bg-white p-1 font-mono text-xs dark:border-neutral-600 dark:bg-neutral-900"
            value={list ?? ""}
            onChange={(e) => setList(e.target.value)}
          />
        )}
        {error && <div className="text-xs text-red-600">{error}</div>}
        <div className="h-56 overflow-auto rounded border border-neutral-300 bg-white text-xs dark:border-neutral-600 dark:bg-neutral-900">
          <table className="w-full">
            <thead className="sticky top-0 bg-neutral-100 dark:bg-neutral-800">
              <tr>
                <th className="px-2 text-left">Old name</th>
                <th className="px-2 text-left">New name</th>
              </tr>
            </thead>
            <tbody>
              {preview.map((p) => (
                <tr key={p.from} className={p.problem ? "text-red-600" : ""} title={p.problem ?? p.from}>
                  <td className="truncate px-2">{p.from.slice(p.from.lastIndexOf("\\") + 1)}</td>
                  <td className="truncate px-2">
                    {p.to}
                    {p.problem ? ` (${p.problem})` : ""}
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      </div>
    </Dialog>
  );
}

/** Edit > Undo History (ACT-015). */
function UndoHistory() {
  const labels = useUi((s) => s.undoLabels);
  useEffect(() => {
    void actions.refreshUndo();
  }, []);
  return (
    <Dialog
      title="Undo History"
      width={420}
      footer={
        <Button primary onClick={() => void actions.undo()} disabled={labels.length === 0}>
          Undo
        </Button>
      }
    >
      {labels.length === 0 ? (
        <span>Nothing to undo.</span>
      ) : (
        <ol className="flex flex-col gap-0.5">
          {labels.map((l, i) => (
            <li key={i} className={i === 0 ? "font-semibold" : "opacity-70"}>
              {l}
            </li>
          ))}
        </ol>
      )}
      <p className="mt-2 text-xs opacity-70">Undo works newest first. Items moved to the Recycle Bin are restored from the Recycle Bin.</p>
    </Dialog>
  );
}

/** The open dialog, if any. */
export function Dialogs() {
  const dialog = useUi((s) => s.dialog);
  if (!dialog) return null;
  switch (dialog.kind) {
    case "organizeFilters":
      return <OrganizeFilters />;
    case "organizeBookmarks":
      return <OrganizeBookmarks />;
    case "addBookmark":
      return <AddBookmark />;
    case "searchHistory":
      return <SearchHistory />;
    case "runHistory":
      return <RunHistory />;
    case "options":
      return dialog.page === undefined ? <Options /> : <Options page={dialog.page} />;
    case "historyOptions":
      return <HistoryOptions />;
    case "advancedSearch":
      return <AdvancedSearch />;
    case "setRunCount":
      return <SetRunCount row={dialog.row} count={dialog.count} />;
    case "addColumns":
      return <AddColumns />;
    case "keyboard":
      return <KeyboardShortcuts />;
    case "rename":
      return <AdvancedRename />;
    case "fileListEditor":
      return <FileListEditor />;
    case "indexJournal":
      return <IndexJournal />;
    case "undoHistory":
      return <UndoHistory />;
  }
}
