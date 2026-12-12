import { describe, expect, it } from "vitest";
import type { OptionDef } from "./api";
import { changes, problemOf } from "./components/Options";
import { homeFlag } from "./store";

const def = (kind: OptionDef["kind"]): OptionDef => ({ key: "k", page: "p", label: "K", kind, later: null, restart: false });

describe("options", () => {
  it("keeps only changed values", () => {
    expect(changes({ a: "1", b: "2" }, { a: "1", b: "3", c: "" })).toEqual([
      ["b", "3"],
      ["c", ""],
    ]);
  });
  it("checks values as the server does", () => {
    expect(problemOf(def({ type: "bool" }), "1")).toBeNull();
    expect(problemOf(def({ type: "bool" }), "yes")).not.toBeNull();
    expect(problemOf(def({ type: "number", min: 0, max: 10 }), "11")).not.toBeNull();
    expect(problemOf(def({ type: "number", min: 0, max: 10 }), "")).not.toBeNull();
    expect(problemOf(def({ type: "number", min: 0, max: 10 }), "7")).toBeNull();
    expect(problemOf(def({ type: "choice", options: [["0", "a"]] }), "1")).not.toBeNull();
  });
  it("reads the Home page's start values", () => {
    expect(homeFlag({}, "matchCase")).toBeNull();
    expect(homeFlag({ match_case: "1" }, "matchCase")).toBe(true);
    expect(homeFlag({ home_match_case: "0", match_case: "1" }, "matchCase")).toBe(false);
    expect(homeFlag({ home_regex: "1" }, "regex")).toBe(true);
  });
});
