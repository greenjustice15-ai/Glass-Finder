import { forwardRef } from "react";
import { actions, type OptionKey, useUi } from "../store";

const OPTIONS: { key: OptionKey; label: string; title: string }[] = [
  { key: "matchCase", label: "Aa", title: "Match Case (Ctrl+I)" },
  { key: "matchWholeWord", label: "ab", title: "Match Whole Word (Ctrl+B)" },
  { key: "matchPath", label: "C:\\", title: "Match Path (Ctrl+U)" },
  { key: "matchDiacritics", label: "é", title: "Match Diacritics (Ctrl+M)" },
];

/** The search box with Everything's Search menu toggles. */
export const SearchBar = forwardRef<HTMLInputElement>(function SearchBar(_props, ref) {
  const request = useUi((s) => s.request);
  return (
    <div className="flex shrink-0 items-center gap-2 border-b border-neutral-300 bg-neutral-100 p-2 dark:border-neutral-700 dark:bg-neutral-800">
      <input
        ref={ref}
        type="text"
        autoFocus
        spellCheck={false}
        autoComplete="off"
        aria-label="Search"
        placeholder="Search"
        value={request.text}
        onChange={(e) => actions.setText(e.target.value)}
        className="h-8 min-w-0 flex-1 rounded border border-neutral-300 bg-white px-2 text-sm text-neutral-900 outline-none focus:border-blue-500 focus:ring-1 focus:ring-blue-500 dark:border-neutral-600 dark:bg-neutral-900 dark:text-neutral-100"
      />
      <div className="flex gap-1" role="group" aria-label="Search options">
        {OPTIONS.map((o) => (
          <button
            key={o.key}
            type="button"
            title={o.title}
            aria-pressed={request[o.key]}
            onClick={() => actions.toggleOption(o.key)}
            className={`h-8 min-w-8 rounded border px-1.5 font-mono text-xs ${
              request[o.key]
                ? "border-blue-600 bg-blue-600 text-white"
                : "border-neutral-300 bg-white text-neutral-700 hover:bg-neutral-200 dark:border-neutral-600 dark:bg-neutral-900 dark:text-neutral-300 dark:hover:bg-neutral-700"
            }`}
          >
            {o.label}
          </button>
        ))}
      </div>
    </div>
  );
});
