import { describe, expect, it } from "vitest";
import type { Row, RowsReply } from "./api";
import { BLOCK, RowCache } from "./rowCache";

function rows(start: number, count: number, total: number): Row[] {
  const out: Row[] = [];
  for (let i = start; i < Math.min(total, start + count); i++) {
    out.push({ name: `r${i}`, path: "C:", folder: false, size: i, modified: null });
  }
  return out;
}

function setup(total: number) {
  const calls: number[] = [];
  let loaded = 0;
  const cache = new RowCache(
    async (viewId, start, count): Promise<RowsReply> => {
      calls.push(start);
      return { viewId, start, rows: rows(start, count, total), stale: false };
    },
    () => loaded++,
  );
  return { cache, calls, loaded: () => loaded };
}

const flush = () => new Promise((r) => setTimeout(r, 0));

describe("RowCache", () => {
  it("loads the visible blocks and one on each side", async () => {
    const { cache, calls } = setup(10_000);
    cache.reset(1, 10_000);
    cache.ensure(BLOCK * 5 + 3, BLOCK * 5 + 30);
    await flush();
    expect(calls.sort((a, b) => a - b)).toEqual([BLOCK * 4, BLOCK * 5, BLOCK * 6]);
    expect(cache.get(BLOCK * 5 + 3)?.name).toBe(`r${BLOCK * 5 + 3}`);
    expect(cache.has(BLOCK * 5, BLOCK * 6 + 1)).toBe(true);
  });

  it("does not ask twice for a block in flight", async () => {
    const { cache, calls } = setup(1000);
    cache.reset(1, 1000);
    cache.ensure(0, 10);
    cache.ensure(0, 10);
    await flush();
    expect(calls).toEqual([0, BLOCK]);
  });

  it("drops replies of an old view and keeps old rows only when asked", async () => {
    const { cache } = setup(1000);
    cache.reset(1, 1000);
    cache.ensure(0, 10);
    cache.reset(2, 1000);
    await flush();
    expect(cache.get(0)).toBeUndefined();
    cache.ensure(0, 10);
    await flush();
    cache.reset(3, 1000, true);
    expect(cache.get(0)?.name).toBe("r0");
    expect(cache.has(0, 10)).toBe(false);
    cache.reset(4, 0, true);
    expect(cache.get(0)).toBeUndefined();
  });

  it("stays bounded while scrolling far", async () => {
    const { cache } = setup(1_000_000);
    cache.reset(1, 1_000_000);
    for (let b = 0; b < 300; b++) {
      cache.ensure(b * BLOCK, b * BLOCK + 20);
      await flush();
    }
    expect(cache.size).toBeLessThanOrEqual(96);
    expect(cache.has(299 * BLOCK, 299 * BLOCK + 20)).toBe(true);
  });
});
