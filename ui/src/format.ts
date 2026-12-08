// Value formatting for the results list, in Everything's style.

const integer = new Intl.NumberFormat(undefined, { maximumFractionDigits: 0 });

/** Sizes as Everything shows them by default: whole kilobytes, rounded up. */
export function formatSize(bytes: number | null): string {
  if (bytes === null) return "";
  return `${integer.format(Math.ceil(bytes / 1024))} KB`;
}

const dateFormat = new Intl.DateTimeFormat(undefined, {
  year: "numeric",
  month: "2-digit",
  day: "2-digit",
  hour: "2-digit",
  minute: "2-digit",
});

/** Date modified in the local time zone, without seconds. */
export function formatDate(ms: number | null): string {
  if (ms === null) return "";
  return dateFormat.format(new Date(ms));
}

export function formatCount(n: number): string {
  return integer.format(n);
}

/** Megabytes for the status bar. */
export function formatMegabytes(bytes: number | null): string {
  if (bytes === null) return "?";
  return `${integer.format(bytes / 1_000_000)} MB`;
}

export function formatSeconds(ms: number): string {
  return `${(ms / 1000).toFixed(1)} s`;
}

/** The full path of a row: `C:\Users` + `x` → `C:\Users\x`; a drive alone → `C:\`. */
export function joinPath(path: string, name: string): string {
  if (path === "") return name.endsWith(":") ? `${name}\\` : name;
  return path.endsWith("\\") ? path + name : `${path}\\${name}`;
}
