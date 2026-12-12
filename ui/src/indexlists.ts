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

/** Folder indexes with their subfolder flags (`folders`, `folder_subfolders`). */
export function folderRows(folders: string | undefined, subfolders: string | undefined): { path: string; subfolders: boolean }[] {
  const flags = splitList(subfolders);
  return splitList(folders).map((path, i) => ({ path, subfolders: flags[i] !== "0" }));
}

/** The two values of folder rows. */
export function folderValues(rows: { path: string; subfolders: boolean }[]): [string, string] {
  return [joinList(rows.map((r) => r.path)), rows.map((r) => (r.subfolders ? "1" : "0")).join(",")];
}
