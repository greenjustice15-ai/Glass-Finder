// Everything's list values (M3.7): `"D:\a,b",E:\c` (quotes keep commas), as
// `exclude::split_list` and `indexing::join_list` read and write them.

/** The items of a list value. */
export function splitList(text: string | undefined): string[] {
  const out: string[] = [];
  let cur = "";
  let quoted = false;
  for (const c of text ?? "") {
    if (c === '"') quoted = !quoted;
    else if ((c === "," || c === ";") && !quoted) {
      if (cur.trim() !== "") out.push(cur.trim());
      cur = "";
    } else cur += c;
  }
  if (cur.trim() !== "") out.push(cur.trim());
  return out;
}

/** A list value from items. */
export function joinList(items: string[]): string {
  return items.map((i) => (/[,;]/.test(i) ? `"${i}"` : i)).join(",");
}

/** A folder index as the Folders page edits it (M3.7a, M3.7b). */
export interface FolderRow {
  path: string;
  subfolders: boolean;
  monitor: boolean;
  /** 0 never, 1 daily at `at`, 2 every `interval` minutes (unit 0) or hours (unit 1). */
  type: string;
  at: string;
  interval: string;
  unit: string;
}

/** The keys of the folder rows, in order. */
export const FOLDER_KEYS = [
  "folders",
  "folder_subfolders",
  "folder_monitor_changes",
  "folder_update_types",
  "folder_update_ats",
  "folder_update_intervals",
  "folder_update_interval_types",
] as const;

/** Folder rows from the settings (missing values take the defaults). */
export function folderRows(value: (k: string) => string | undefined): FolderRow[] {
  const [sub, mon, types, ats, ints, units] = FOLDER_KEYS.slice(1).map((k) => splitList(value(k)));
  return splitList(value("folders")).map((path, i) => ({
    path,
    subfolders: sub?.[i] !== "0",
    monitor: mon?.[i] !== "0",
    type: types?.[i] ?? "1",
    at: ats?.[i] ?? "03:00",
    interval: ints?.[i] ?? "1",
    unit: units?.[i] ?? "1",
  }));
}

/** The settings of folder rows, key by key. */
export function folderValues(rows: FolderRow[]): [string, string][] {
  const flag = (b: boolean) => (b ? "1" : "0");
  const cols: string[] = [
    joinList(rows.map((r) => r.path)),
    rows.map((r) => flag(r.subfolders)).join(","),
    rows.map((r) => flag(r.monitor)).join(","),
    rows.map((r) => r.type).join(","),
    rows.map((r) => r.at).join(","),
    rows.map((r) => r.interval).join(","),
    rows.map((r) => r.unit).join(","),
  ];
  return FOLDER_KEYS.map((k, i) => [k, cols[i] ?? ""]);
}
