// The Options dialog (M3.6, PARITY section 6): pages on the left, the page's
// settings on the right, drawn from the list in `options.rs`. OK and Apply
// check and save every change; each page has Restore Defaults. The Keyboard
// page carries the shortcut editor of M3.4, the Advanced page every key.

import { useEffect, useMemo, useState } from "react";
import { api, type DriveRow, type OptionDef, type OptionsDto } from "../api";
import { FOLDER_KEYS, type FolderRow, folderRows, folderValues, joinList, splitList } from "../indexlists";
import { shortcutOf } from "../keys";
import { actions } from "../store";
import { Button, Dialog } from "./Dialog";
import { KeymapEditor } from "./Dialogs";

const INPUT =
  "h-7 rounded border border-neutral-300 bg-white px-1.5 dark:border-neutral-600 dark:bg-neutral-900 disabled:opacity-50";

/** The changed values only: key → value. */
export function changes(values: Record<string, string>, edits: Record<string, string>): [string, string][] {
  return Object.entries(edits).filter(([k, v]) => values[k] !== v);
}

/** Why a typed value is not valid, if it is not (the server checks again). */
export function problemOf(def: OptionDef, value: string): string | null {
  switch (def.kind.type) {
    case "bool":
      return value === "0" || value === "1" ? null : `${def.label}: on or off`;
    case "number": {
      const n = Number(value);
      return value.trim() !== "" && Number.isInteger(n) && n >= def.kind.min && n <= def.kind.max
        ? null
        : `${def.label}: a number from ${def.kind.min} to ${def.kind.max}`;
    }
    case "choice":
      return def.kind.options.some(([v]) => v === value) ? null : `${def.label}: not one of the choices`;
    default:
      return null;
  }
}

function HotkeyInput({ value, disabled, onChange }: { value: string; disabled: boolean; onChange: (v: string) => void }) {
  return (
    <div className="flex items-center gap-1">
      <input
        className={`${INPUT} w-48`}
        disabled={disabled}
        readOnly
        value={value}
        placeholder="Press a shortcut"
        onKeyDown={(e) => {
          e.preventDefault();
          e.stopPropagation();
          if (e.key === "Escape") return;
          if ((e.key === "Backspace" || e.key === "Delete") && !e.ctrlKey && !e.altKey && !e.shiftKey) {
            onChange("");
            return;
          }
          const s = shortcutOf(e.nativeEvent);
          // A global hotkey needs a modifier (Everything's rule).
          if (s && s.includes("+")) onChange(s);
        }}
      />
      <Button disabled={disabled} onClick={() => onChange("")}>
        Clear
      </Button>
    </div>
  );
}

/** A list setting: one row per item, Add (picker or typed), Remove. */
function ListEditor({ pick, value, disabled, onChange }: { pick: "folder" | "file" | "text"; value: string; disabled: boolean; onChange: (v: string) => void }) {
  const items = splitList(value);
  const [typed, setTyped] = useState("");
  const add = (item: string | null) => {
    if (item && item.trim() !== "" && !items.includes(item.trim())) onChange(joinList([...items, item.trim()]));
  };
  return (
    <div className="flex flex-col gap-1">
      <div className="max-h-40 min-h-12 overflow-auto rounded border border-neutral-300 dark:border-neutral-600">
        {items.map((it, i) => (
          <div key={it} className="flex items-center gap-2 border-b border-neutral-200 px-2 py-0.5 dark:border-neutral-700">
            <span className="min-w-0 flex-1 truncate font-mono text-[12px]" title={it}>
              {it}
            </span>
            <Button disabled={disabled} onClick={() => onChange(joinList(items.filter((_, j) => j !== i)))}>
              Remove
            </Button>
          </div>
        ))}
      </div>
      <div className="flex items-center gap-1">
        <input className={`${INPUT} flex-1`} disabled={disabled} placeholder="Type a path or filter" value={typed} onChange={(e) => setTyped(e.target.value)} />
        <Button
          disabled={disabled || typed.trim() === ""}
          onClick={() => {
            add(typed);
            setTyped("");
          }}
        >
          Add
        </Button>
        {pick !== "text" && (
          <Button disabled={disabled} onClick={() => void (pick === "folder" ? api.pickFolder() : api.pickFileList()).then(add, () => {})}>
            {pick === "folder" ? "Add Folder..." : "Add File List..."}
          </Button>
        )}
      </div>
    </div>
  );
}

/** The drives with their own include choice (OPTS-012). */
function DrivesTable({ onChoice }: { onChoice: (values: [string, string][]) => void }) {
  const [drives, setDrives] = useState<DriveRow[] | null>(null);
  useEffect(() => {
    void api.indexDrives().then(setDrives, () => setDrives([]));
  }, []);
  if (!drives) return <p>Reading the drives...</p>;
  return (
    <table className="w-full border-collapse">
      <thead>
        <tr className="text-left text-neutral-500">
          <th className="px-2">Drive</th>
          <th className="px-2">File system</th>
          <th className="px-2">Kind</th>
          <th className="px-2">Indexed</th>
          <th className="px-2" title="Drives read by Glass Finder itself (not NTFS through the service) are watched for changes">
            Monitor
          </th>
        </tr>
      </thead>
      <tbody>
        {drives.map((d) => (
          <tr key={d.letter} className="border-t border-neutral-200 dark:border-neutral-700">
            <td className="px-2">{d.letter}:</td>
            <td className="px-2">{d.fileSystem || "-"}</td>
            <td className="px-2">{d.kind}</td>
            <td className="px-2">
              <input
                type="checkbox"
                disabled={d.family === "none" || d.family === "network"}
                checked={d.included}
                onChange={(e) => {
                  const on = e.target.checked;
                  void api.driveChoice(d.letter, on).then((values) => {
                    onChoice(values);
                    setDrives(drives.map((x) => (x.letter === d.letter ? { ...x, included: on } : x)));
                  });
                }}
              />
            </td>
            <td className="px-2">
              <input
                type="checkbox"
                disabled={d.family === "none" || d.family === "ntfs" || d.family === "network" || !d.included}
                checked={d.monitored && d.family !== "ntfs"}
                onChange={(e) => {
                  const on = e.target.checked;
                  void api.driveChoice(d.letter, on, true).then((values) => {
                    onChoice(values);
                    setDrives(drives.map((x) => (x.letter === d.letter ? { ...x, monitored: on } : x)));
                  });
                }}
              />
            </td>
          </tr>
        ))}
      </tbody>
    </table>
  );
}

/** Folder indexes with subfolders, monitoring, a rescan schedule and
 * Rescan Now (OPTS-013). */
function FoldersPage({ value, set }: { value: (k: string) => string; set: (k: string, v: string) => void }) {
  const rows = folderRows(value);
  const save = (next: FolderRow[]) => {
    for (const [k, v] of folderValues(next)) set(k, v);
  };
  const edit = (i: number, patch: Partial<FolderRow>) => save(rows.map((x, j) => (j === i ? { ...x, ...patch } : x)));
  return (
    <div className="flex flex-col gap-2">
      <p className="text-neutral-600 dark:text-neutral-300">
        Each folder becomes a root named by its path. Monitored folders are read again a second after a change; schedules read them again at a time or
        interval. Changes apply with OK or Apply.
      </p>
      <div className="overflow-auto rounded border border-neutral-300 dark:border-neutral-600">
        {rows.map((r, i) => (
          <div key={r.path} className="flex flex-col gap-1 border-b border-neutral-200 px-2 py-1 dark:border-neutral-700">
            <div className="flex items-center gap-2">
              <span className="min-w-0 flex-1 truncate font-mono text-[12px]" title={r.path}>
                {r.path}
              </span>
              <Button onClick={() => void api.rescan(r.path)}>Rescan Now</Button>
              <Button onClick={() => save(rows.filter((_, j) => j !== i))}>Remove</Button>
            </div>
            <div className="flex flex-wrap items-center gap-3">
              <label className="flex items-center gap-1">
                <input type="checkbox" checked={r.subfolders} onChange={(e) => edit(i, { subfolders: e.target.checked })} />
                Subfolders
              </label>
              <label className="flex items-center gap-1">
                <input type="checkbox" checked={r.monitor} onChange={(e) => edit(i, { monitor: e.target.checked })} />
                Monitor changes
              </label>
              <select className={INPUT} value={r.type} onChange={(e) => edit(i, { type: e.target.value })} aria-label="Rescan">
                <option value="0">Never rescan</option>
                <option value="1">Rescan every day at</option>
                <option value="2">Rescan every</option>
              </select>
              {r.type === "1" && (
                <input className={`${INPUT} w-20`} type="time" value={r.at} onChange={(e) => edit(i, { at: e.target.value })} aria-label="Time" />
              )}
              {r.type === "2" && (
                <>
                  <input
                    className={`${INPUT} w-16`}
                    value={r.interval}
                    onChange={(e) => edit(i, { interval: e.target.value.replace(/\D/g, "") || "1" })}
                    aria-label="Interval"
                  />
                  <select className={INPUT} value={r.unit} onChange={(e) => edit(i, { unit: e.target.value })} aria-label="Unit">
                    <option value="0">minutes</option>
                    <option value="1">hours</option>
                  </select>
                </>
              )}
            </div>
          </div>
        ))}
      </div>
      <div>
        <Button
          onClick={() =>
            void api.pickFolder().then((p) => {
              if (p && !rows.some((r) => r.path.toLowerCase() === p.toLowerCase()))
                save([...rows, { path: p, subfolders: true, monitor: true, type: "1", at: "03:00", interval: "1", unit: "1" }]);
            }, () => {})
          }
        >
          Add Folder...
        </Button>
      </div>
    </div>
  );
}

/** Keys a page draws itself, so the generic rows leave them out. */
const CUSTOM_KEYS = new Set([...FOLDER_KEYS, "ntfs_volume_monitors", "refs_volume_monitors", "fat_volume_monitors", "ntfs_volume_paths", "ntfs_volume_includes", "refs_volume_paths", "refs_volume_includes", "fat_volume_paths", "fat_volume_includes"]);

function Setting({
  def,
  value,
  onChange,
}: {
  def: OptionDef;
  value: string;
  onChange: (v: string) => void;
}) {
  const disabled = def.later !== null;
  const note = def.later ? ` (later: ${def.later})` : def.restart ? " (after a restart)" : "";
  const kind = def.kind;
  if (kind.type === "bool") {
    return (
      <label className={`flex items-center gap-2 ${disabled ? "opacity-60" : ""}`} title={def.key}>
        <input type="checkbox" disabled={disabled} checked={value === "1"} onChange={(e) => onChange(e.target.checked ? "1" : "0")} />
        <span>
          {def.label}
          <span className="text-neutral-500">{note}</span>
        </span>
      </label>
    );
  }
  return (
    <label className={`flex flex-col gap-0.5 ${disabled ? "opacity-60" : ""}`} title={def.key}>
      <span>
        {def.label}
        <span className="text-neutral-500">{note}</span>
      </span>
      {kind.type === "choice" ? (
        <select className={`${INPUT} max-w-96`} disabled={disabled} value={value} onChange={(e) => onChange(e.target.value)}>
          {kind.options.map(([v, l]) => (
            <option key={v} value={v}>
              {l}
            </option>
          ))}
        </select>
      ) : kind.type === "hotkey" ? (
        <HotkeyInput value={value} disabled={disabled} onChange={onChange} />
      ) : kind.type === "list" ? (
        <ListEditor pick={kind.pick} value={value} disabled={disabled} onChange={onChange} />
      ) : (
        <input
          className={`${INPUT} ${kind.type === "number" ? "w-24" : "w-full"}`}
          disabled={disabled}
          value={value}
          inputMode={kind.type === "number" ? "numeric" : undefined}
          onChange={(e) => onChange(kind.type === "number" ? e.target.value.replace(/[^\d-]/g, "") : e.target.value)}
        />
      )}
    </label>
  );
}

/** Every key with its value and default: filter, only modified, edit, reset
 * (OPTS-021). */
function Advanced({
  dto,
  value,
  onChange,
}: {
  dto: OptionsDto;
  value: (k: string) => string;
  onChange: (k: string, v: string) => void;
}) {
  const [filter, setFilter] = useState("");
  const [modified, setModified] = useState(false);
  const rows = dto.values.filter(([k, , d]) => k.includes(filter.toLowerCase()) && (!modified || value(k) !== d));
  return (
    <div className="flex h-full flex-col gap-2">
      <div className="flex items-center gap-3">
        <input className={`${INPUT} flex-1`} placeholder="Filter" value={filter} onChange={(e) => setFilter(e.target.value)} />
        <label className="flex items-center gap-1">
          <input type="checkbox" checked={modified} onChange={(e) => setModified(e.target.checked)} />
          Show only modified
        </label>
      </div>
      <div className="min-h-0 flex-1 overflow-auto rounded border border-neutral-300 dark:border-neutral-600">
        <table className="w-full border-collapse">
          <tbody>
            {rows.map(([k, , d]) => (
              <tr key={k} className="border-b border-neutral-200 dark:border-neutral-700">
                <td className={`px-2 py-0.5 font-mono text-[12px] ${value(k) !== d ? "font-bold" : ""}`}>{k}</td>
                <td className="px-1 py-0.5">
                  <input className={`${INPUT} w-full`} value={value(k)} onChange={(e) => onChange(k, e.target.value)} />
                </td>
                <td className="px-1">
                  <Button disabled={value(k) === d} onClick={() => onChange(k, d)}>
                    Reset
                  </Button>
                </td>
              </tr>
            ))}
          </tbody>
        </table>
      </div>
    </div>
  );
}

export function Options({ page: first }: { page?: string }) {
  const [dto, setDto] = useState<OptionsDto | null>(null);
  const [page, setPage] = useState(first ?? "general");
  const [edits, setEdits] = useState<Record<string, string>>({});
  const [problem, setProblem] = useState<string | null>(null);
  const [note, setNote] = useState<string | null>(null);
  useEffect(() => {
    void api.getOptions().then(setDto, (e) => setProblem(String(e)));
  }, []);
  const values = useMemo(() => Object.fromEntries((dto?.values ?? []).map(([k, v]) => [k, v])), [dto]);
  const defaults = useMemo(() => Object.fromEntries((dto?.values ?? []).map(([k, , d]) => [k, d])), [dto]);
  const value = (k: string) => edits[k] ?? values[k] ?? "";
  const set = (k: string, v: string) => setEdits((e) => ({ ...e, [k]: v }));
  if (!dto) {
    return (
      <Dialog title="Options" width={820}>
        {problem ?? "Loading..."}
      </Dialog>
    );
  }
  const apply = async (): Promise<boolean> => {
    const list = changes(values, edits);
    for (const [k, v] of list) {
      const def = dto.options.find((o) => o.key === k);
      const p = def ? problemOf(def, v) : null;
      if (p) {
        setProblem(p);
        if (def) setPage(def.page);
        return false;
      }
    }
    try {
      if (list.length > 0) await api.setOptions(list);
      setProblem(null);
      const restart = list.some(([k]) => dto.options.find((o) => o.key === k)?.restart);
      setNote(restart ? "Some changes apply when Glass Finder starts next." : null);
      await actions.saveSettings({});
      setDto(await api.getOptions());
      setEdits({});
      return true;
    } catch (e) {
      setProblem(String(e));
      return false;
    }
  };
  const restore = () => {
    if (page === "keyboard") actions.setKeymap({});
    const keys = page === "advanced" ? Object.keys(defaults) : dto.options.filter((o) => o.page === page).map((o) => o.key);
    setEdits((e) => ({ ...e, ...Object.fromEntries(keys.map((k) => [k, defaults[k] ?? ""])) }));
  };
  const onPage = dto.options.filter((o) => o.page === page);
  return (
    <Dialog
      title="Options"
      width={820}
      footer={
        <>
          <span className="mr-auto flex items-center gap-2">
            <Button
              onClick={() =>
                void api.exportSettings().then(
                  (p) => p && setNote(`Settings exported to ${p}.`),
                  (e) => setProblem(String(e)),
                )
              }
            >
              Export...
            </Button>
            <Button
              onClick={() =>
                void api.importSettings().then(
                  async (r) => {
                    if (!r) return;
                    const [n, problems] = r;
                    setNote(`${n} settings imported.${problems.length > 0 ? ` Skipped: ${problems.join("; ")}` : ""}`);
                    await actions.saveSettings({});
                    setDto(await api.getOptions());
                    setEdits({});
                  },
                  (e) => setProblem(String(e)),
                )
              }
            >
              Import...
            </Button>
            <Button onClick={restore}>Restore Defaults</Button>
          </span>
          <Button
            primary
            onClick={() =>
              void apply().then((ok) => {
                if (ok) actions.openDialog(null);
              })
            }
          >
            OK
          </Button>
          <Button onClick={() => void apply()}>Apply</Button>
        </>
      }
    >
      <div className="flex h-[440px] gap-3">
        <nav className="w-40 shrink-0 overflow-auto border-r border-neutral-300 pr-2 dark:border-neutral-600" aria-label="Pages">
          {dto.pages.map(([id, title]) => (
            <button
              key={id}
              type="button"
              className={`block w-full rounded px-2 py-1 text-left ${
                id === page ? "bg-(--gf-accent) text-white" : "hover:bg-neutral-200 dark:hover:bg-neutral-700"
              }`}
              onClick={() => setPage(id)}
            >
              {title}
            </button>
          ))}
        </nav>
        <div className="flex min-w-0 flex-1 flex-col gap-2 overflow-auto">
          {problem && <div className="rounded bg-red-100 px-2 py-1 text-red-900 dark:bg-red-900/40 dark:text-red-100">{problem}</div>}
          {note && <div className="rounded bg-blue-100 px-2 py-1 text-blue-900 dark:bg-blue-900/40 dark:text-blue-100">{note}</div>}
          {page === "advanced" ? (
            <Advanced dto={dto} value={value} onChange={set} />
          ) : (
            <>
              {page === "folders" && <FoldersPage value={value} set={set} />}
              {page === "volumes" && (
                <DrivesTable onChoice={(values) => setEdits((e) => ({ ...e, ...Object.fromEntries(values) }))} />
              )}
              {onPage.filter((def) => !CUSTOM_KEYS.has(def.key)).map((def) => (
                <Setting key={def.key} def={def} value={value(def.key)} onChange={(v) => set(def.key, v)} />
              ))}
              {page === "keyboard" && (
                <div className="mt-2 border-t border-neutral-300 pt-2 dark:border-neutral-600">
                  <KeymapEditor />
                </div>
              )}
              {page === "indexes" && <IndexesPage />}
              {(page === "filelists" || page === "indexes") && (
                <div>
                  <Button onClick={() => void api.rescan(null)}>Rescan All Now</Button>
                </div>
              )}
            </>
          )}
        </div>
      </div>
    </Dialog>
  );
}

/** The Indexes page (OPTS-011): what is indexed now, and Force Rebuild. The
 * index settings themselves come with M3.7. */
function IndexesPage() {
  return (
    <div className="flex flex-col gap-2">
      <p className="text-neutral-600 dark:text-neutral-300">
        Glass Finder reads NTFS volumes through the Glass Finder service when it runs and follows their changes; other drives, folder indexes and file lists
        are read when it starts and when these settings change. Changing what is indexed, or which columns, indexes again.
      </p>
      <div>
        <Button onClick={() => void api.rebuildIndex()}>Force Rebuild</Button>
      </div>
    </div>
  );
}
