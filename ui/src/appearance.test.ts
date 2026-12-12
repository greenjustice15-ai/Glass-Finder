import { describe, expect, it } from "vitest";
import { accentOf, isDark, rowHeightFor } from "./appearance";

describe("appearance", () => {
  it("reads the theme, the accent and the row height", () => {
    expect(isDark("1", false)).toBe(true);
    expect(isDark("2", true)).toBe(false);
    expect(isDark("0", true)).toBe(true);
    expect(isDark(undefined, false)).toBe(false);
    expect(accentOf("#12abef")).toBe("#12abef");
    expect(accentOf("#abc")).toBe("#abc");
    expect(accentOf("blue")).toBeNull();
    expect(accentOf("")).toBeNull();
    expect(rowHeightFor(13)).toBe(22);
    expect(rowHeightFor(20)).toBe(34);
  });
});
