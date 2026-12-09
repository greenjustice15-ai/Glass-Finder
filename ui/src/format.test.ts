import { expect, it } from "vitest";
import { formatSize, joinPath, splitHighlights } from "./format";

it("splits text at the highlighted ranges", () => {
  expect(splitHighlights("report.pdf", undefined)).toEqual([{ text: "report.pdf", hit: false }]);
  expect(splitHighlights("report.pdf", [[0, 3], [7, 10]])).toEqual([
    { text: "rep", hit: true },
    { text: "ort.", hit: false },
    { text: "pdf", hit: true },
  ]);
  // UTF-16 offsets: the emoji is two code units.
  expect(splitHighlights("😀x", [[2, 3]])).toEqual([
    { text: "😀", hit: false },
    { text: "x", hit: true },
  ]);
  // Ranges past the end are clipped.
  expect(splitHighlights("ab", [[1, 9]])).toEqual([
    { text: "a", hit: false },
    { text: "b", hit: true },
  ]);
});

it("shows sizes in whole kilobytes, rounded up", () => {
  expect(formatSize(null)).toBe("");
  expect(formatSize(0)).toBe("0 KB");
  expect(formatSize(1)).toBe("1 KB");
  expect(formatSize(1024)).toBe("1 KB");
  expect(formatSize(1025)).toBe("2 KB");
});

it("joins paths like Explorer takes them", () => {
  expect(joinPath("", "C:")).toBe("C:\\");
  expect(joinPath("C:", "Users")).toBe("C:\\Users");
  expect(joinPath("C:\\Users", "x.txt")).toBe("C:\\Users\\x.txt");
});
