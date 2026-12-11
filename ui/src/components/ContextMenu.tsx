import { useEffect, useRef } from "react";
import { actions, rowCache, useUi } from "../store";

const ITEMS: { label: string; keys: string; run: (row: number) => void }[] = [
  { label: "Open", keys: "Enter", run: (r) => void actions.open(r, false) },
  { label: "Open Path", keys: "Ctrl+Enter", run: (r) => void actions.open(r, true) },
  { label: "Copy Full Path", keys: "Ctrl+Shift+C", run: (r) => void actions.copyPath(r) },
  { label: "Copy Name", keys: "", run: (r) => void actions.copyName(r) },
  {
    label: "Set Run Count...",
    keys: "",
    run: (r) => actions.openDialog({ kind: "setRunCount", row: r, count: rowCache.get(r)?.runCount ?? 0 }),
  },
];

/** Right-click menu of a result row. */
export function ContextMenu() {
  const menu = useUi((s) => s.menu);
  const ref = useRef<HTMLDivElement>(null);

  useEffect(() => {
    if (!menu) return;
    const close = (e: MouseEvent) => {
      if (!ref.current?.contains(e.target as Node)) actions.openMenu(null);
    };
    window.addEventListener("mousedown", close);
    window.addEventListener("blur", () => actions.openMenu(null), { once: true });
    return () => window.removeEventListener("mousedown", close);
  }, [menu]);

  if (!menu) return null;
  const x = Math.min(menu.x, window.innerWidth - 220);
  const y = Math.min(menu.y, window.innerHeight - 150);
  return (
    <div
      ref={ref}
      role="menu"
      className="fixed z-10 w-52 rounded border border-neutral-300 bg-white py-1 text-[13px] shadow-lg dark:border-neutral-600 dark:bg-neutral-800 dark:text-neutral-100"
      style={{ left: x, top: y }}
    >
      {ITEMS.map((item) => (
        <button
          key={item.label}
          type="button"
          role="menuitem"
          className="flex w-full justify-between px-3 py-1 text-left hover:bg-blue-600 hover:text-white"
          onClick={() => {
            actions.openMenu(null);
            item.run(menu.row);
          }}
        >
          <span>{item.label}</span>
          <span className="opacity-60">{item.keys}</span>
        </button>
      ))}
    </div>
  );
}
