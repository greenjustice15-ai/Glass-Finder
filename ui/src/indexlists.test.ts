import { describe, expect, it } from "vitest";
import { folderRows, folderValues, joinList, splitList } from "./indexlists";

describe("index lists", () => {
  it("reads and writes Everything's lists", () => {
    expect(splitList('"D:\\a,b",E:\\c')).toEqual(["D:\\a,b", "E:\\c"]);
    expect(splitList("*.tmp;*.bak")).toEqual(["*.tmp", "*.bak"]);
    expect(splitList("")).toEqual([]);
    expect(joinList(["D:\\a,b", "E:\\c"])).toBe('"D:\\a,b",E:\\c');
    const rows = folderRows("D:\\x,E:\\y", "1,0");
    expect(rows).toEqual([
      { path: "D:\\x", subfolders: true },
      { path: "E:\\y", subfolders: false },
    ]);
    expect(folderValues(rows)).toEqual(["D:\\x,E:\\y", "1,0"]);
    expect(folderRows("D:\\x", "")).toEqual([{ path: "D:\\x", subfolders: true }]);
  });
});
