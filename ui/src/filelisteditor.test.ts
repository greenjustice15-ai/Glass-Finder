import { describe, expect, it } from "vitest";
import { clickSelection, filetimeMs } from "./components/FileListEditor";

describe("file list editor", () => {
  it("converts FILETIME and selects rows", () => {
    expect(filetimeMs(116444736000000000)).toBe(0);
    expect(filetimeMs(116444736000000000 + 10000 * 1500)).toBe(1500);
    expect(filetimeMs(null)).toBeNull();
    expect(clickSelection([1, 2], 5, false)).toEqual([5]);
    expect(clickSelection([1, 2], 5, true)).toEqual([1, 2, 5]);
    expect(clickSelection([1, 2], 2, true)).toEqual([1]);
  });
});
