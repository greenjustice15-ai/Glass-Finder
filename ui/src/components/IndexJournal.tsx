// Index > Index Journal (IDX-048, M3.7d): what the live updates changed,
// newest first, with an action filter, a search box, Open Path, Copy Full
// Path, Export and Clear.
import { useEffect, useState } from "react";
import { api, type JournalRow } from "../api";
import { formatDate } from "../format";
import { Button, Dialog } from "./Dialog";
import { filetimeMs } from "./FileListEditor";

/** The folder holding a journal row's item. */
export function parentOf(path: string): string {
  const i = path.lastIndexOf("\\");
  return i <= 0 ? path : path.slice(0, i);
}

export function IndexJournal() {
  const [rows, setRows] = useState<JournalRow[]>([]);
  const [total, setTotal] = useState(0);
  const [names, setNames] = useState<string[]>([]);
  const [action, setAction] = useState("");
  const [text, setText] = useState("");
  const [selected, setSelected] = useState<number | null>(null);
  const [message, setMessage] = useState("");
  const load = () =>
    void api.journalRows(action, text).then(
      (r) => {
        setRows(r.rows);
        setTotal(r.total);
        setNames(r.actions);
      },
      (e: unknown) => setMessage(String(e)),
    );
  useEffect(load, [action, text]);
  const row = rows.find((r) => r.id === selected);
  return (
    <Dialog
      title="Index Journal"
      width={900}
      footer={
        <>
          <Button onClick={() => void api.journalClear().then(load)} disabled={total === 0}>
            Clear
          </Button>
          <Button
            onClick={() =>
              void api.journalExport(action, text).then(
                (p) => p && setMessage(`Exported to ${p}`),
                (e: unknown) => setMessage(String(e)),
              )
            }
            disabled={rows.length === 0}
          >
            Export...
          </Button>
        </>
      }
    >
      <div className="flex flex-col gap-2">
        <div className="flex flex-wrap items-center gap-2">
          <label className="flex items-center gap-1">
            Search:
            <input
              className="rounded border border-neutral-300 bg-white px-1 dark:border-neutral-600 dark:bg-neutral-900"
              value={text}
              onChange={(e) => setText(e.target.value)}
            />
          </label>
          <label className="flex items-center gap-1">
            Action:
            <select
              className="rounded border border-neutral-300 bg-white px-1 dark:border-neutral-600 dark:bg-neutral-900"
              value={action}
              onChange={(e) => setAction(e.target.value)}
            >
              <option value="">All actions</option>
              {names.map((n) => (
                <option key={n} value={n}>
                  {n}
                </option>
              ))}
            </select>
          </label>
          <Button onClick={load}>Refresh</Button>
          <Button
            disabled={!row}
            onClick={() => row && void api.revealPath(row.path).catch((e: unknown) => setMessage(String(e)))}
          >
            Open Path
          </Button>
          <Button
            disabled={!row}
            onClick={() => row && void navigator.clipboard.writeText(row.path).then(() => setMessage(`Copied ${row.path}`))}
          >
            Copy Full Path
          </Button>
        </div>
        <div className="h-[50vh] overflow-auto rounded border border-neutral-300 dark:border-neutral-600">
          <table className="w-full border-collapse text-[12px]">
            <thead className="sticky top-0 bg-neutral-100 dark:bg-neutral-700">
              <tr className="text-left">
                <th className="px-2 text-right">ID</th>
                <th className="px-2">Date</th>
                <th className="px-2">Action</th>
                <th className="px-2">Name</th>
              </tr>
            </thead>
            <tbody>
              {rows.map((r) => (
                <tr
                  key={r.id}
                  aria-selected={r.id === selected}
                  className={`cursor-default ${r.id === selected ? "bg-[var(--gf-accent,#2563eb)] text-white" : ""}`}
                  onClick={() => setSelected(r.id)}
                >
                  <td className="px-2 text-right tabular-nums">{r.id}</td>
                  <td className="px-2 tabular-nums">{formatDate(filetimeMs(r.date))}</td>
                  <td className="px-2">{r.action}</td>
                  <td className="truncate px-2 font-mono" title={r.path}>
                    {r.path}
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
        <p className="min-h-5 text-neutral-600 dark:text-neutral-300">
          {rows.length} of {total} changes{message ? ` · ${message}` : ""}
        </p>
      </div>
    </Dialog>
  );
}
