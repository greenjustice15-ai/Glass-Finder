import { describe, expect, it } from "vitest";
import {
  DEFAULT_COLUMNS,
  formatAttributes,
  formatColumns,
  formatDuration,
  formatSizeAs,
  moveColumn,
  parseColumns,
  resizeColumn,
  toggleColumn,
  valueColumns,
} from "./columns";

describe("column layout", () => {
  it("reads and writes the INI value", () => {
    expect(parseColumns("")).toEqual(DEFAULT_COLUMNS);
    const c = parseColumns("path:300, name:200,extension:x,path:1,size:5");
    expect(c).toEqual([
      { name: "path", width: 300 },
      { name: "name", width: 200 },
      { name: "extension", width: 120 },
      { name: "size", width: 32 },
    ]);
    expect(formatColumns(c)).toBe("path:300,name:200,extension:120,size:32");
    expect(parseColumns("size:90")[0]).toEqual({ name: "name", width: 280 });
  });

  it("shows, hides, moves and resizes", () => {
    let c = toggleColumn(DEFAULT_COLUMNS, "extension");
    expect(c.map((x) => x.name)).toEqual(["name", "path", "size", "date-modified", "extension"]);
    expect(toggleColumn(c, "name")).toBe(c);
    c = moveColumn(c, 4, 1);
    expect(c.map((x) => x.name)).toEqual(["name", "extension", "path", "size", "date-modified"]);
    c = toggleColumn(c, "path");
    expect(valueColumns(c)).toEqual(["extension"]);
    expect(resizeColumn(c, "size", 10_000).find((x) => x.name === "size")?.width).toBe(4000);
  });
});

describe("values", () => {
  it("formats sizes in every format and standard", () => {
    const d = (sizeFormat: "auto" | "bytes" | "kb" | "mb", sizeStandard: "jedec" | "iec" | "metric" = "jedec") => ({
      sizeFormat,
      sizeStandard,
    });
    expect(formatSizeAs(null, d("kb"))).toBe("");
    expect(formatSizeAs(1, d("kb"))).toBe("1 KB");
    expect(formatSizeAs(1025, d("kb", "iec"))).toBe("2 KiB");
    expect(formatSizeAs(1500, d("kb", "metric"))).toBe("2 kB");
    expect(formatSizeAs(999, d("auto"))).toBe("999 bytes");
    expect(formatSizeAs(1536, d("auto"))).toMatch(/^1[.,]5 KB$/);
    expect(formatSizeAs(5 * 1024 ** 3, d("auto"))).toMatch(/^5[.,]0 GB$/);
    expect(formatSizeAs(1024 * 1024, d("mb"))).toMatch(/^1[.,]0 MB$/);
    expect(formatSizeAs(12, d("bytes"))).toBe("12 bytes");
  });

  it("formats attributes and durations", () => {
    expect(formatAttributes(0x1 | 0x20 | 0x2)).toBe("RHA");
    expect(formatAttributes(0x10)).toBe("D");
    expect(formatDuration(65 * 10_000_000)).toBe("1:05");
    expect(formatDuration(3661 * 10_000_000)).toBe("1:01:01");
  });
});
