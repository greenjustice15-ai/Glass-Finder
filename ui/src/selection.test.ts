import { describe, expect, it } from "vitest";
import * as S from "./selection";

describe("selection", () => {
  it("clicks, shift and ctrl", () => {
    let s = S.single(5);
    expect(S.count(s)).toBe(1);
    s = S.extend(s, 2);
    expect(s.ranges).toEqual([[2, 5]]);
    expect(s.anchor).toBe(5);
    s = S.toggle(s, 3);
    expect(s.ranges).toEqual([
      [2, 2],
      [4, 5],
    ]);
    expect(S.contains(s, 3)).toBe(false);
    expect(S.contains(s, 4)).toBe(true);
    s = S.toggle(s, 3);
    expect(s.ranges).toEqual([[2, 5]]);
    s = S.extendKeep(S.single(10), 12);
    s = S.extendKeep({ ...s, anchor: 1 }, 3);
    expect(s.ranges).toEqual([
      [1, 3],
      [10, 12],
    ]);
    expect(S.rows(s)).toEqual([1, 2, 3, 10, 11, 12]);
    expect(S.rows(s, 2)).toEqual([1, 2]);
  });

  it("selects all, inverts and clamps", () => {
    const a = S.all(2_000_000);
    expect(S.count(a)).toBe(2_000_000);
    expect(S.contains(a, 1_999_999)).toBe(true);
    const i = S.invert({ ranges: [[2, 3]], anchor: 2, focus: 2 }, 6);
    expect(i.ranges).toEqual([
      [0, 1],
      [4, 5],
    ]);
    expect(S.clamp(a, 10).ranges).toEqual([[0, 9]]);
    expect(S.clamp(S.single(20), 10)).toEqual({ ranges: [], anchor: 9, focus: 9 });
    expect(S.all(0)).toEqual(S.NONE);
  });
});
