import { describe, expect, it } from "vitest";
import { folderRows, folderValues, joinList, splitList } from "./indexlists";

describe("index lists", () => {
  it("reads and writes Everything's lists", () => {
    expect(splitList('"D:\\a,b",E:\\c')).toEqual(["D:\\a,b", "E:\\c"]);
    expect(splitList("*.tmp;*.bak")).toEqual(["*.tmp", "*.bak"]);
    expect(splitList("")).toEqual([]);
    expect(joinList(["D:\\a,b", "E:\\c"])).toBe('"D:\\a,b",E:\\c');
  });
  it("reads and writes folder rows", () => {
    const s: Record<string, string> = { folders: "D:\\x,E:\\y", folder_subfolders: "1,0", folder_update_types: "2,0", folder_update_intervals: "15", folder_update_interval_types: "0" };
    const rows = folderRows((k) => s[k]);
    expect(rows[0]).toEqual({ path: "D:\\x", subfolders: true, monitor: true, type: "2", at: "03:00", interval: "15", unit: "0" });
    expect(rows[1]).toEqual({ path: "E:\\y", subfolders: false, monitor: true, type: "0", at: "03:00", interval: "1", unit: "1" });
    const v = Object.fromEntries(folderValues(rows));
    expect(v["folders"]).toBe("D:\\x,E:\\y");
    expect(v["folder_update_types"]).toBe("2,0");
    expect(v["folder_monitor_changes"]).toBe("1,1");
  });
});
