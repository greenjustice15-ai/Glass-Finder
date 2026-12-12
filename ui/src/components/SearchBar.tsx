import { forwardRef, useRef, useState } from "react";
import { actions, type OptionKey, searchNow, useUi } from "../store";

const OPTIONS: { key: OptionKey; label: string; title: string }[] = [
  { key: "matchCase", label: "Aa", title: "Match Case (Ctrl+I)" },
  { key: "matchWholeWord", label: "ab", title: "Match Whole Word (Ctrl+B)" },
  { key: "matchPath", label: "C:\\", title: "Match Path (Ctrl+U)" },
  { key: "matchDiacritics", label: "é", title: "Match Diacritics (Ctrl+M)" },
  { key: "regex", label: ".*", title: "Enable Regex (Ctrl+R)" },
];

/** The filter dropdown right of the search box (FLT-008). */
function FilterSelect() {
  const filters = useUi((s) => s.lists.filters);
  const filter = useUi((s) => s.request.filter);
  if (filters.length === 0) return null;
  const everything = filters.find((f) => f.search.trim() === "")?.name ?? "Everything";
  return (
    <select
      aria-label="Filter"
      title="Filter (Search menu, Organize Filters: Ctrl+Shift+F)"
      value={filter === "" ? everything : filter}
      onChange={(e) => actions.setFilter(e.target.value)}
      className="h-8 max-w-40 rounded border border-neutral-300 bg-white px-1 text-sm text-neutral-900 dark:border-neutral-600 dark:bg-neutral-900 dark:text-neutral-100"
    >
      {filters.some((f) => f.search.trim() === "") ? null : <option value={everything}>Everything</option>}
      {filters.map((f) => (
        <option key={f.name} value={f.name}>
          {f.name}
        </option>
      ))}
    </select>
  );
}

/** Search history suggestions under the search box (HIST-003). */
function Suggestions({ active, onPick }: { active: number; onPick: (s: string) => void }) {
  const suggestions = useUi((s) => s.suggestions);
  if (!suggestions) return null;
  return (
    <div role="listbox" aria-label="Search suggestions" className="absolute left-0 right-0 top-full z-20 mt-0.5 rounded border border-neutral-300 bg-white py-1 text-sm shadow-lg dark:border-neutral-600 dark:bg-neutral-900">
      {suggestions.map((s, i) => (
        <div
          key={s}
          role="option"
          aria-selected={i === active}
          className={`cursor-default truncate px-2 py-0.5 ${i === active ? "bg-blue-600 text-white" : "hover:bg-blue-50 dark:hover:bg-neutral-800"}`}
          onMouseDown={(e) => {
            e.preventDefault();
            onPick(s);
          }}
        >
          {s}
        </div>
      ))}
    </div>
  );
}

/** The search box with Everything's Search menu toggles and the filter. */
export const SearchBar = forwardRef<HTMLInputElement>(function SearchBar(_props, ref) {
  const request = useUi((s) => s.request);
  const suggestions = useUi((s) => s.suggestions);
  const [active, setActive] = useState(-1);
  const clickSelect = useRef(false);
  const pick = (s: string) => {
    setActive(-1);
    actions.takeSuggestion(s);
  };
  return (
    <div className="flex shrink-0 items-center gap-2 border-b border-neutral-300 bg-neutral-100 p-2 dark:border-neutral-700 dark:bg-neutral-800">
      <div className="relative min-w-0 flex-1">
        <input
          ref={ref}
          type="text"
          autoFocus
          spellCheck={false}
          autoComplete="off"
          aria-label="Search"
          aria-autocomplete="list"
          aria-expanded={suggestions !== null}
          placeholder="Search"
          value={request.text}
          onChange={(e) => {
            setActive(-1);
            actions.setText(e.target.value);
          }}
          onMouseUp={(e) => {
            // Select the search on mouse click (OPTS-004): the first click
            // into the box selects all of it.
            if (clickSelect.current && useUi.getState().settings["select_search_on_mouse_click"] !== "0") {
              e.currentTarget.select();
              e.preventDefault();
            }
            clickSelect.current = false;
          }}
          onMouseDown={(e) => {
            clickSelect.current = document.activeElement !== e.currentTarget;
          }}
          onBlur={() => actions.closeSuggestions()}
          onKeyDown={(e) => {
            const ctrl = e.ctrlKey || e.metaKey;
            // Ctrl+Space and Alt+Down open the suggestions (HIST-003).
            if ((ctrl && e.key === " ") || (e.altKey && e.key === "ArrowDown" && !suggestions)) {
              e.preventDefault();
              e.stopPropagation();
              setActive(-1);
              void actions.suggest(request.text);
              return;
            }
            // Enter searches when typing does not (OPTS-004).
            if (e.key === "Enter" && !suggestions && useUi.getState().settings["search_as_you_type"] === "0") {
              e.preventDefault();
              e.stopPropagation();
              searchNow();
              return;
            }
            if (!suggestions) return;
            if (e.key === "ArrowDown" || e.key === "ArrowUp") {
              e.preventDefault();
              e.stopPropagation();
              const d = e.key === "ArrowDown" ? 1 : -1;
              setActive((a) => Math.max(-1, Math.min(suggestions.length - 1, a + d)));
            } else if (e.key === "Enter" && active >= 0) {
              e.preventDefault();
              e.stopPropagation();
              pick(suggestions[active]!);
            } else if (e.key === "Escape" || (e.altKey && e.key === "ArrowUp")) {
              e.preventDefault();
              e.stopPropagation();
              actions.closeSuggestions();
            }
          }}
          className="h-8 w-full rounded border border-neutral-300 bg-white px-2 text-sm text-neutral-900 outline-none focus:border-blue-500 focus:ring-1 focus:ring-blue-500 dark:border-neutral-600 dark:bg-neutral-900 dark:text-neutral-100"
        />
        <Suggestions active={active} onPick={pick} />
      </div>
      <FilterSelect />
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
