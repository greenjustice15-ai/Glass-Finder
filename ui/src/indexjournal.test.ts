import { describe, expect, it } from "vitest";
import { parentOf } from "./components/IndexJournal";

describe("index journal", () => {
  it("finds the folder of a row", () => {
    expect(parentOf("C:\\a\\b.txt")).toBe("C:\\a");
    expect(parentOf("C:")).toBe("C:");
  });
});
