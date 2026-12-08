// Fixed-row-height virtual scrolling (ARCHITECTURE 9). Only the visible rows
// exist in the DOM. Browsers cap an element's height (Chromium at about 33.5
// million pixels), and 2 million rows of 22 px pass that, so the scrollable
// height is capped at MAX_SCROLL_PX and scroll positions are scaled onto the
// full ("virtual") height.

export const MAX_SCROLL_PX = 8_000_000;

export interface Range {
  /** First row drawn. */
  first: number;
  /** Last row drawn (inclusive); first - 1 when there is nothing to draw. */
  last: number;
  /** Pixel offset of row `first` from the top of the viewport (0 or less). */
  offset: number;
  /** Height of the scrollable content. */
  scrollHeight: number;
}

function scale(count: number, rowHeight: number, viewport: number) {
  const total = count * rowHeight;
  const scrollHeight = Math.min(total, MAX_SCROLL_PX);
  const maxScroll = Math.max(0, scrollHeight - viewport);
  const maxVirtual = Math.max(0, total - viewport);
  const ratio = maxScroll > 0 ? maxVirtual / maxScroll : 1;
  return { scrollHeight, maxScroll, maxVirtual, ratio };
}

/** The rows to draw for a scroll position. */
export function visibleRange(
  scrollTop: number,
  count: number,
  rowHeight: number,
  viewport: number,
): Range {
  const s = scale(count, rowHeight, viewport);
  if (count === 0) return { first: 0, last: -1, offset: 0, scrollHeight: 0 };
  const top = Math.min(Math.max(0, scrollTop), s.maxScroll);
  const virtualTop = Math.min(top * s.ratio, s.maxVirtual);
  const first = Math.min(count - 1, Math.floor(virtualTop / rowHeight));
  const offset = first * rowHeight - virtualTop;
  const rows = Math.ceil((viewport - offset) / rowHeight);
  const last = Math.min(count - 1, first + Math.max(rows, 1) - 1);
  return { first, last, offset, scrollHeight: s.scrollHeight };
}

/**
 * The scroll position that brings `row` fully into view with the least
 * movement, or `null` if it is visible already.
 */
export function scrollToShow(
  row: number,
  scrollTop: number,
  count: number,
  rowHeight: number,
  viewport: number,
): number | null {
  const s = scale(count, rowHeight, viewport);
  const virtualTop = Math.min(Math.max(0, scrollTop) * s.ratio, s.maxVirtual);
  const rowTop = row * rowHeight;
  let target: number;
  if (rowTop < virtualTop) target = rowTop;
  else if (rowTop + rowHeight > virtualTop + viewport) target = rowTop + rowHeight - viewport;
  else return null;
  // Round up so the row is not cut off by a fraction of a pixel.
  const top = s.ratio > 0 ? target / s.ratio : 0;
  return Math.min(s.maxScroll, Math.max(0, target > virtualTop ? Math.ceil(top) : Math.floor(top)));
}

/** Rows per page for Page Up / Page Down. */
export function pageRows(rowHeight: number, viewport: number): number {
  return Math.max(1, Math.floor(viewport / rowHeight) - 1);
}
