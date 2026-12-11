import { describe, expect, it } from "vitest";
import { bindings, commandFor, formatOverrides, parseOverrides, setKeys, usersOf } from "./keymap";

const key = (k: string, mods: Partial<{ ctrl: boolean; shift: boolean; alt: boolean }> = {}, code?: string) => ({
  key: k,
  ctrlKey: mods.ctrl ?? false,
  shiftKey: mods.shift ?? false,
  altKey: mods.alt ?? false,
  metaKey: false,
  code,
});

describe("keymap", () => {
  it("runs Everything's default keys in their scopes", () => {
    expect(commandFor(key("i", { ctrl: true }, "KeyI"), "search", {})).toBe("search.matchCase");
    expect(commandFor(key("3", { ctrl: true }, "Digit3"), "list", {})).toBe("sort.size");
    expect(commandFor(key("+", { ctrl: true }, "BracketRight"), "list", {})).toBe("columns.autoFit");
    expect(commandFor(key("F3"), "search", {})).toBe("search.focus");
    // Ctrl+A selects text in the search box and rows in the list.
    expect(commandFor(key("a", { ctrl: true }, "KeyA"), "search", {})).toBeNull();
    expect(commandFor(key("a", { ctrl: true }, "KeyA"), "list", {})).toBe("list.selectAll");
  });

  it("changes keys, saves them and falls back to the defaults", () => {
    let o = setKeys({}, "search.matchCase", ["ctrl+shift+i"]);
    expect(o).toEqual({ "search.matchCase": ["Ctrl+Shift+I"] });
    expect(commandFor(key("I", { ctrl: true, shift: true }, "KeyI"), "list", o)).toBe("search.matchCase");
    expect(commandFor(key("i", { ctrl: true }, "KeyI"), "list", o)).toBeNull();
    expect(usersOf("Ctrl+B", o)).toEqual(["search.matchWholeWord"]);
    o = setKeys(o, "list.invertSelection", ["Ctrl+Shift+A"]);
    const text = formatOverrides(o);
    expect(text).toBe("search.matchCase=Ctrl+Shift+I|list.invertSelection=Ctrl+Shift+A");
    expect(parseOverrides(text)).toEqual(o);
    expect(parseOverrides("unknown=Ctrl+Q|search.regex=")).toEqual({ "search.regex": [] });
    expect(bindings(parseOverrides("search.regex=")).get("search.regex")).toEqual([]);
    expect(setKeys(o, "search.matchCase", ["Ctrl+I"])).toEqual({ "list.invertSelection": ["Ctrl+Shift+A"] });
  });
});
