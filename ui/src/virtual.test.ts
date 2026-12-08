import { describe, expect, it } from "vitest";
import { MAX_SCROLL_PX, pageRows, scrollToShow, visibleRange } from "./virtual";

describe("visibleRange", () => {
  it("draws nothing for no rows", () => {
    expect(visibleRange(0, 0, 22, 440)).toEqual({ first: 0, last: -1, offset: 0, scrollHeight: 0 });
  });

  it("maps scroll positions directly below the cap", () => {
    const r = visibleRange(22 * 10 + 5, 1000, 22, 440);
    expect(r.first).toBe(10);
    expect(r.offset).toBe(-5);
    expect(r.last).toBe(30);
    expect(r.scrollHeight).toBe(22_000);
  });

  it("clamps the last row to the count", () => {
    expect(visibleRange(0, 3, 22, 440).last).toBe(2);
  });

  it("scales huge lists so the last row is reachable", () => {
    const count = 2_000_000;
    const viewport = 440;
    const end = visibleRange(MAX_SCROLL_PX - viewport, count, 22, viewport);
    expect(end.scrollHeight).toBe(MAX_SCROLL_PX);
    expect(end.last).toBe(count - 1);
    const middle = visibleRange((MAX_SCROLL_PX - viewport) / 2, count, 22, viewport);
    expect(Math.abs(middle.first - count / 2)).toBeLessThan(20);
  });
});

describe("scrollToShow", () => {
  it("leaves a visible row alone", () => {
    expect(scrollToShow(5, 0, 1000, 22, 440)).toBeNull();
  });

  it("scrolls down just enough and up to the row", () => {
    expect(scrollToShow(20, 0, 1000, 22, 440)).toBe(22 * 21 - 440);
    expect(scrollToShow(3, 2200, 1000, 22, 440)).toBe(66);
  });

  it("reaches rows of a scaled list", () => {
    const count = 2_000_000;
    const top = scrollToShow(count - 1, 0, count, 22, 440);
    expect(top).not.toBeNull();
    const r = visibleRange(top ?? 0, count, 22, 440);
    expect(r.last).toBe(count - 1);
  });
});

it("pages by a screen minus one row", () => {
  expect(pageRows(22, 440)).toBe(19);
  expect(pageRows(22, 10)).toBe(1);
});
