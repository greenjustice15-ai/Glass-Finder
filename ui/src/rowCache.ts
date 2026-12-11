// Row-window cache (ARCHITECTURE 9): the UI never holds the result set. It
// asks the shell for blocks of rows of the current view and keeps a bounded
// number of them; rows not loaded yet are drawn as placeholders.

import type { Row, RowsReply } from "./api";

export const BLOCK = 128;
const MAX_BLOCKS = 96;

export type FetchRows = (viewId: number, start: number, count: number) => Promise<RowsReply>;

export class RowCache {
  private viewId = 0;
  private count = 0;
  private blocks = new Map<number, Row[]>();
  // The last view's rows, drawn until the new ones arrive, so the list does
  // not flicker when the index changes under an unchanged search.
  private previous = new Map<number, Row[]>();
  private pending = new Set<number>();
  private center = 0;

  constructor(
    private readonly fetchRows: FetchRows,
    private readonly onLoaded: () => void,
  ) {}

  /**
   * Forgets the rows; rows of `viewId` (with `count` rows) come next. With
   * `keepOld`, the old rows stay visible until their block is replaced.
   */
  reset(viewId: number, count: number, keepOld = false): void {
    this.viewId = viewId;
    this.count = count;
    this.previous = keepOld ? this.blocks : new Map();
    this.blocks = new Map();
    this.pending.clear();
  }

  get(row: number): Row | undefined {
    if (row >= this.count) return undefined;
    const b = Math.floor(row / BLOCK);
    return (this.blocks.get(b) ?? this.previous.get(b))?.[row % BLOCK];
  }

  /** True if every row in `first..=last` of the current view is loaded. */
  has(first: number, last: number): boolean {
    for (let b = Math.floor(first / BLOCK); b <= Math.floor(last / BLOCK); b++) {
      if (!this.blocks.has(b)) return false;
    }
    return true;
  }

  /** Loads the blocks covering `first..=last` plus one block on each side. */
  ensure(first: number, last: number): void {
    if (this.viewId === 0 || last < first) return;
    const a = Math.floor(first / BLOCK);
    const z = Math.floor(last / BLOCK);
    const lo = Math.max(0, a - 1);
    const hi = Math.min(Math.floor((this.count - 1) / BLOCK), z + 1);
    this.center = Math.floor((a + z) / 2);
    // Visible blocks first, then the neighbours.
    for (let b = a; b <= z; b++) this.load(b);
    if (lo < a) this.load(lo);
    if (hi > z) this.load(hi);
  }

  private load(block: number): void {
    if (this.blocks.has(block) || this.pending.has(block)) return;
    const viewId = this.viewId;
    this.pending.add(block);
    this.fetchRows(viewId, block * BLOCK, BLOCK).then(
      (reply) => {
        if (viewId !== this.viewId) return;
        this.pending.delete(block);
        if (reply.stale) return;
        this.blocks.set(block, reply.rows);
        this.previous.delete(block);
        this.evict();
        this.onLoaded();
      },
      () => {
        if (viewId === this.viewId) this.pending.delete(block);
      },
    );
  }

  /** Drops the blocks farthest from the visible ones past MAX_BLOCKS. */
  private evict(): void {
    if (this.blocks.size <= MAX_BLOCKS) return;
    const far = [...this.blocks.keys()].sort(
      (x, y) => Math.abs(y - this.center) - Math.abs(x - this.center),
    );
    for (const b of far.slice(0, this.blocks.size - MAX_BLOCKS)) this.blocks.delete(b);
  }

  /** Up to `max` loaded rows of the current view (for auto-fit). */
  loaded(max: number): Row[] {
    const out: Row[] = [];
    for (const block of this.blocks.values()) {
      for (const r of block) {
        if (out.length >= max) return out;
        out.push(r);
      }
    }
    return out;
  }

  /** Number of cached blocks of the current view. */
  get size(): number {
    return this.blocks.size;
  }
}
