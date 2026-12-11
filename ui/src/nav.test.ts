import { describe, expect, it } from "vitest";
import { NavHistory } from "./nav";

describe("navigation history", () => {
  it("goes back and forward and drops the forward part on a new state", () => {
    const n = new NavHistory<string>((a, b) => a === b);
    expect(n.back()).toBeUndefined();
    n.push("a");
    n.push("a");
    n.push("b");
    n.push("c");
    expect(n.back()).toBe("b");
    expect(n.back()).toBe("a");
    expect(n.back()).toBeUndefined();
    expect(n.forward()).toBe("b");
    n.push("d");
    expect(n.canForward()).toBe(false);
    expect(n.back()).toBe("b");
    expect(n.back()).toBe("a");
  });

  it("keeps at most max states", () => {
    const n = new NavHistory<number>((a, b) => a === b, 3);
    for (const i of [1, 2, 3, 4]) n.push(i);
    expect(n.back()).toBe(3);
    expect(n.back()).toBe(2);
    expect(n.back()).toBeUndefined();
  });
});
