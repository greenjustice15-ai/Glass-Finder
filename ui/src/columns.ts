// Result columns (M3.4, PARITY 3.1): which columns are shown, in what order
// and how wide, saved in the INI as `columns` ("name:280,path:400,...");
// and how their values are shown.

import type { ColumnInfo, Row } from "./api";

export interface ColumnLayout {
  /** Property name (`name`, `date-modified`, `extension`, ...). */
  name: string;
  /** Width in pixels. */
  width: number;
}

/** Everything's default columns (COL-001): Name, Path, Size, Date Modified. */
export const DEFAULT_COLUMNS: ColumnLayout[] = [
  { name: "name", width: 280 },
  { name: "path", width: 400 },
  { name: "size", width: 96 },
  { name: "date-modified", width: 148 },
];

export const MIN_WIDTH = 32;
export const MAX_WIDTH = 4000;

/** Columns whose values come in a row's own fields; the others are asked
 * for by name and come in `values`. */
export const ROW_FIELDS = new Set(["name", "path", "size", "date-modified"]);

/** Reads the INI value; the defaults when it is empty or unreadable. */
export function parseColumns(text: string | undefined): ColumnLayout[] {
  if (!text || text.trim() === "") return DEFAULT_COLUMNS;
  const out: ColumnLayout[] = [];
  for (const part of text.split(",")) {
    const [name, width] = part.split(":").map((s) => s.trim());
    if (!name || out.some((c) => c.name === name)) continue;
    const w = Number.parseInt(width ?? "", 10);
    out.push({ name, width: clampWidth(Number.isNaN(w) ? 120 : w) });
  }
  // The name column is always shown, first if it was dropped.
  if (!out.some((c) => c.name === "name")) out.unshift({ name: "name", width: 280 });
  return out;
}

export function formatColumns(columns: ColumnLayout[]): string {
  return columns.map((c) => `${c.name}:${Math.round(c.width)}`).join(",");
}

export function clampWidth(w: number): number {
  return Math.max(MIN_WIDTH, Math.min(MAX_WIDTH, Math.round(w)));
}

/** Shows `name` (after `after`, or last) or hides it; the name column stays. */
export function toggleColumn(columns: ColumnLayout[], name: string, width = 120): ColumnLayout[] {
  if (columns.some((c) => c.name === name)) {
    return name === "name" ? columns : columns.filter((c) => c.name !== name);
  }
  return [...columns, { name, width: clampWidth(width) }];
}

/** Moves column `from` to index `to`. */
export function moveColumn(columns: ColumnLayout[], from: number, to: number): ColumnLayout[] {
  if (from === to || from < 0 || from >= columns.length) return columns;
  const next = [...columns];
  const [c] = next.splice(from, 1);
  next.splice(Math.max(0, Math.min(next.length, to)), 0, c!);
  return next;
}

export function resizeColumn(columns: ColumnLayout[], name: string, width: number): ColumnLayout[] {
  return columns.map((c) => (c.name === name ? { ...c, width: clampWidth(width) } : c));
}

/** The names asked for in `values`, in column order. */
export function valueColumns(columns: ColumnLayout[]): string[] {
  return columns.map((c) => c.name).filter((n) => !ROW_FIELDS.has(n));
}

// ----- values ----------------------------------------------------------------

export type SizeFormat = "auto" | "bytes" | "kb" | "mb";
export type SizeStandard = "jedec" | "iec" | "metric";

export interface DisplaySettings {
  sizeFormat: SizeFormat;
  sizeStandard: SizeStandard;
}

export const DEFAULT_DISPLAY: DisplaySettings = { sizeFormat: "kb", sizeStandard: "jedec" };

const integer = new Intl.NumberFormat(undefined, { maximumFractionDigits: 0 });
const decimal = new Intl.NumberFormat(undefined, { minimumFractionDigits: 1, maximumFractionDigits: 1 });

/** A size (COL-006): Auto picks the largest unit under 1000, KB and MB are
 * rounded up as Everything does. */
export function formatSizeAs(bytes: number | null, d: DisplaySettings): string {
  if (bytes === null) return "";
  const base = d.sizeStandard === "metric" ? 1000 : 1024;
  const unit = (u: string) =>
    d.sizeStandard === "iec" ? `${u[0]}iB` : d.sizeStandard === "metric" && u === "KB" ? "kB" : u;
  switch (d.sizeFormat) {
    case "bytes":
      return `${integer.format(bytes)} bytes`;
    case "kb":
      return `${integer.format(Math.ceil(bytes / base))} ${unit("KB")}`;
    case "mb":
      return `${decimal.format(Math.ceil((bytes / base / base) * 10) / 10)} ${unit("MB")}`;
    case "auto": {
      if (bytes < 1000) return `${integer.format(bytes)} bytes`;
      const units = ["KB", "MB", "GB", "TB", "PB"];
      let v = bytes / base;
      let i = 0;
      while (v >= 1000 && i < units.length - 1) {
        v /= base;
        i++;
      }
      return `${v < 100 ? decimal.format(Math.ceil(v * 10) / 10) : integer.format(Math.ceil(v))} ${unit(units[i]!)}`;
    }
  }
}

const dateFormat = new Intl.DateTimeFormat(undefined, {
  year: "numeric",
  month: "2-digit",
  day: "2-digit",
  hour: "2-digit",
  minute: "2-digit",
});

/** Windows attribute letters in Everything's order. */
const ATTRIBUTES: [number, string][] = [
  [0x1, "R"],
  [0x2, "H"],
  [0x4, "S"],
  [0x10, "D"],
  [0x20, "A"],
  [0x80, "N"],
  [0x100, "T"],
  [0x200, "P"],
  [0x400, "L"],
  [0x800, "C"],
  [0x1000, "O"],
  [0x2000, "I"],
  [0x4000, "E"],
  [0x10000, "V"],
];

export function formatAttributes(a: number): string {
  return ATTRIBUTES.filter(([bit]) => (a & bit) !== 0)
    .map(([, l]) => l)
    .join("");
}

/** 100 ns ticks as h:mm:ss. */
export function formatDuration(ticks: number): string {
  const s = Math.floor(ticks / 10_000_000);
  const h = Math.floor(s / 3600);
  const m = Math.floor((s % 3600) / 60);
  const pad = (n: number) => String(n).padStart(2, "0");
  return h > 0 ? `${h}:${pad(m)}:${pad(s % 60)}` : `${m}:${pad(s % 60)}`;
}

/** A value of an extra column, by the column's kind. */
export function formatValue(kind: string, v: number | string | null | undefined, d: DisplaySettings): string {
  if (v === null || v === undefined) return "";
  if (typeof v === "string") return v;
  switch (kind) {
    case "size":
      return formatSizeAs(v, d);
    case "date":
      return dateFormat.format(new Date(v));
    case "attributes":
      return formatAttributes(v);
    case "duration":
      return formatDuration(v);
    default:
      return integer.format(v);
  }
}

/** The text of column `name` in `row` (`values` in `valueNames` order). */
export function cellText(
  row: Row,
  name: string,
  kind: string,
  valueNames: string[],
  d: DisplaySettings,
): string {
  switch (name) {
    case "name":
      return row.name;
    case "path":
      return row.path;
    case "size":
      return formatSizeAs(row.size, d);
    case "date-modified":
      return row.modified === null ? "" : dateFormat.format(new Date(row.modified));
  }
  const i = valueNames.indexOf(name);
  return i < 0 ? "" : formatValue(kind, row.values?.[i], d);
}

/** Right-aligned kinds (numbers). */
export function alignRight(kind: string): boolean {
  return kind === "size" || kind === "number" || kind === "fixed" || kind === "duration";
}

/** A title for a column without the catalog (before it loads). */
export function fallbackTitle(name: string): string {
  return name
    .split("-")
    .map((w) => (w ? w[0]!.toUpperCase() + w.slice(1) : w))
    .join(" ");
}

export function infoOf(all: ColumnInfo[], name: string): ColumnInfo {
  return (
    all.find((c) => c.name === name) ?? {
      name,
      title: fallbackTitle(name),
      kind: name === "size" ? "size" : name.startsWith("date") ? "date" : "text",
      available: true,
      core: false,
    }
  );
}

/** The sort column for Ctrl+1 to Ctrl+9 (KEY-036). */
export const SORT_SHORTCUTS = [
  "name",
  "path",
  "size",
  "extension",
  "type",
  "date-modified",
  "date-created",
  "attributes",
  "date-recently-changed",
];
