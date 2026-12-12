// The File List Editor (EFU-010, M3.7c): a list of files and folders kept
// apart from the index, edited in the shell and saved as an `.efu`.
import { useEffect, useState } from "react";
import { api, type EditorActionName, type EditorState } from "../api";
import { formatDate, formatSize } from "../format";
import { actions } from "../store";
import { Button, Dialog } from "./Dialog";

/** Rows drawn at most; the rest are counted. */
const SHOWN = 5000;

/** Milliseconds since 1970 of a FILETIME. */
export function filetimeMs(ft: number | null): number | null {
  return ft === null ? null : Math.round((ft - 116444736000000000) / 10000);
}

/** The row selection after a click: one row, or toggled with Ctrl. */
export function clickSelection(selected: number[], row: number, ctrl: boolean): number[] {
  if (!ctrl) return [row];
  return selected.includes(row) ? selected.filter((r) => r !== row) : [...selected, row];
}

export function FileListEditor() {
  const [state, setState] = useState<EditorState | null>(null);
  const [selected, setSelected] = useState<number[]>([]);
  const [message, setMessage] = useState("");
  const [busy, setBusy] = useState(false);
  useEffect(() => {
    void api.editorState().then(setState, (e: unknown) => setMessage(String(e)));
  }, []);
  const run = async (action: EditorActionName) => {
    setBusy(true);
    try {
      const r = await api.editorAction(action, action === "remove" ? selected : []);
      setState(r.state);
      setMessage(r.message);
      if (action !== "add_file" && action !== "add_folder" && action !== "import") setSelected([]);
    } catch (e) {
      setMessage(String(e));
    } finally {
      setBusy(false);
    }
  };
  const rows = state?.rows ?? [];
  const title = `File List Editor${state?.path ? ` - ${state.path}` : ""}${state?.changed ? " *" : ""}`;
  const button = (label: string, action: EditorActionName, disabled = false) => (
    <Button onClick={() => void run(action)} disabled={busy || disabled}>
      {label}
    </Button>
  );
  return (
    <Dialog
      title={title}
      width={900}
      footer={
        <>
          {button("Save", "save", rows.length === 0 && !state?.path)}
          {button("Save As...", "save_as")}
          {button("Export...", "export", rows.length === 0)}
        </>
      }
    >
      <div className="flex flex-col gap-2">
        <div className="flex flex-wrap gap-2">
          {button("New", "new")}
          {button("Open...", "open")}
          {button("Import...", "import")}
          {button("Add File...", "add_file")}
          {button("Add Folder...", "add_folder")}
          {button("Remove", "remove", selected.length === 0)}
          {button("Remove Duplicates", "dedupe", rows.length === 0)}
          {button("Update", "update", rows.length === 0)}
          <Button
            disabled={busy || !state?.path || state.changed}
            onClick={() => {
              const p = state?.path;
              if (!p) return;
              actions.openDialog(null);
              void actions.openFileList(p);
            }}
          >
            Search This List
          </Button>
        </div>
        <div className="h-[50vh] overflow-auto rounded border border-neutral-300 dark:border-neutral-600">
          <table className="w-full border-collapse text-[12px]">
            <thead className="sticky top-0 bg-neutral-100 dark:bg-neutral-700">
              <tr className="text-left">
                <th className="px-2">Path</th>
                <th className="px-2 text-right">Size</th>
                <th className="px-2">Date Modified</th>
              </tr>
            </thead>
            <tbody>
              {rows.slice(0, SHOWN).map((r, i) => (
                <tr
                  key={i}
                  aria-selected={selected.includes(i)}
                  className={`cursor-default ${selected.includes(i) ? "bg-[var(--gf-accent,#2563eb)] text-white" : ""}`}
                  onClick={(e) => setSelected(clickSelection(selected, i, e.ctrlKey || e.metaKey))}
                >
                  <td className="truncate px-2 font-mono" title={r.path}>
                    {r.path}
                    {r.folder ? "\\" : ""}
                  </td>
                  <td className="px-2 text-right tabular-nums">{r.folder ? "" : formatSize(r.size)}</td>
                  <td className="px-2 tabular-nums">{formatDate(filetimeMs(r.modified))}</td>
                </tr>
              ))}
            </tbody>
          </table>
          {rows.length > SHOWN && <p className="p-2 text-neutral-500">and {rows.length - SHOWN} more rows</p>}
        </div>
        <p className="min-h-5 text-neutral-600 dark:text-neutral-300">
          {rows.length} rows{selected.length > 0 ? `, ${selected.length} selected` : ""}
          {message ? ` · ${message}` : ""}
        </p>
      </div>
    </Dialog>
  );
}
