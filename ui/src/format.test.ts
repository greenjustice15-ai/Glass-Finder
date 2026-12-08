import { expect, it } from "vitest";
import { formatSize, joinPath } from "./format";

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
