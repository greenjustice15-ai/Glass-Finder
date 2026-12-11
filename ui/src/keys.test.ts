import { describe, expect, it } from "vitest";
import { matches, normalizeShortcut, shortcutOf } from "./keys";

const ev = (key: string, mods: Partial<{ ctrl: boolean; shift: boolean; alt: boolean }> = {}, code?: string) => ({
  key,
  code,
  ctrlKey: mods.ctrl ?? false,
  shiftKey: mods.shift ?? false,
  altKey: mods.alt ?? false,
  metaKey: false,
});

describe("shortcuts", () => {
  it("names key events", () => {
    expect(shortcutOf(ev("f", { ctrl: true, shift: true }))).toBe("Ctrl+Shift+F");
    expect(shortcutOf(ev("ArrowLeft", { alt: true }))).toBe("Alt+Left");
    expect(shortcutOf(ev("F3"))).toBe("F3");
    expect(shortcutOf(ev("Control", { ctrl: true }))).toBe("");
    expect(shortcutOf(ev("!", { ctrl: true, shift: true }, "Digit1"))).toBe("Ctrl+Shift+1");
  });

  it("normalises stored text", () => {
    expect(normalizeShortcut("shift+ctrl+f")).toBe("Ctrl+Shift+F");
    expect(normalizeShortcut(" Ctrl + 1 ")).toBe("Ctrl+1");
    expect(normalizeShortcut("")).toBe("");
    expect(normalizeShortcut("327")).toBe("");
  });

  it("matches events", () => {
    expect(matches(ev("1", { ctrl: true, shift: true }), "Ctrl+Shift+1")).toBe(true);
    expect(matches(ev("1", { ctrl: true }), "Ctrl+Shift+1")).toBe(false);
    expect(matches(ev("1", { ctrl: true }), "")).toBe(false);
  });
});
