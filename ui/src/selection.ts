// Selection of result rows (M3.4, PARITY SEL-001, SEL-002, KEY-015,
// KEY-016): ranges of rows, so selecting all of two million rows costs
// nothing; an anchor for Shift and a focus row the keyboard moves.

/** Inclusive row ranges, sorted and not touching, plus anchor and focus. */
export interface Selection {
  ranges: [number, number][];
  /** Where Shift extends from; -1 for none. */
  anchor: number;
  /** The focused row (keyboard); -1 for none. */
  focus: number;
}

export const NONE: Selection = { ranges: [], anchor: -1, focus: -1 };

function normalize(ranges: [number, number][]): [number, number][] {
  const sorted = ranges
    .map(([a, b]): [number, number] => (a <= b ? [a, b] : [b, a]))
    .sort((x, y) => x[0] - y[0]);
  const out: [number, number][] = [];
  for (const [a, b] of sorted) {
    const last = out[out.length - 1];
    if (last && a <= last[1] + 1) last[1] = Math.max(last[1], b);
    else out.push([a, b]);
  }
  return out;
}

/** Only `row` (click; arrow keys). */
export function single(row: number): Selection {
  return row < 0 ? NONE : { ranges: [[row, row]], anchor: row, focus: row };
}

/** The anchor to `row` (Shift+click; Shift+arrow). */
export function extend(sel: Selection, row: number): Selection {
  const anchor = sel.anchor >= 0 ? sel.anchor : row;
  return { ranges: normalize([[anchor, row]]), anchor, focus: row };
}

/** Adds the anchor to `row` to what is selected (Ctrl+Shift+click). */
export function extendKeep(sel: Selection, row: number): Selection {
  const anchor = sel.anchor >= 0 ? sel.anchor : row;
  return { ranges: normalize([...sel.ranges, [anchor, row]]), anchor, focus: row };
}

/** Flips `row` (Ctrl+click; Ctrl+Space). */
export function toggle(sel: Selection, row: number): Selection {
  if (!contains(sel, row)) {
    return { ranges: normalize([...sel.ranges, [row, row]]), anchor: row, focus: row };
  }
  const ranges: [number, number][] = [];
  for (const [a, b] of sel.ranges) {
    if (row < a || row > b) ranges.push([a, b]);
    else {
      if (a < row) ranges.push([a, row - 1]);
      if (row < b) ranges.push([row + 1, b]);
    }
  }
  return { ranges, anchor: row, focus: row };
}

/** Moves the focus only (Ctrl+arrow). */
export function focusOnly(sel: Selection, row: number): Selection {
  return { ...sel, focus: row };
}

/** Every row (Ctrl+A). */
export function all(count: number): Selection {
  return count <= 0 ? NONE : { ranges: [[0, count - 1]], anchor: 0, focus: 0 };
}

/** Every row that is not selected (Edit > Invert Selection). */
export function invert(sel: Selection, count: number): Selection {
  const ranges: [number, number][] = [];
  let at = 0;
  for (const [a, b] of sel.ranges) {
    if (a > at) ranges.push([at, a - 1]);
    at = b + 1;
  }
  if (at < count) ranges.push([at, count - 1]);
  return { ranges, anchor: sel.anchor, focus: sel.focus };
}

export function contains(sel: Selection, row: number): boolean {
  let lo = 0;
  let hi = sel.ranges.length - 1;
  while (lo <= hi) {
    const mid = (lo + hi) >> 1;
    const [a, b] = sel.ranges[mid]!;
    if (row < a) hi = mid - 1;
    else if (row > b) lo = mid + 1;
    else return true;
  }
  return false;
}

export function count(sel: Selection): number {
  return sel.ranges.reduce((n, [a, b]) => n + b - a + 1, 0);
}

/** The selected rows, up to `max` of them, in order. */
export function rows(sel: Selection, max = Number.MAX_SAFE_INTEGER): number[] {
  const out: number[] = [];
  for (const [a, b] of sel.ranges) {
    for (let r = a; r <= b && out.length < max; r++) out.push(r);
    if (out.length >= max) break;
  }
  return out;
}

/** Drops rows past `n` (the results got fewer). */
export function clamp(sel: Selection, n: number): Selection {
  const ranges = sel.ranges
    .filter(([a]) => a < n)
    .map(([a, b]): [number, number] => [a, Math.min(b, n - 1)]);
  const fit = (r: number) => (r >= n ? n - 1 : r);
  return { ranges, anchor: fit(sel.anchor), focus: fit(sel.focus) };
}
