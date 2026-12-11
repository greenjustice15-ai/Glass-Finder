import { type ReactNode, useEffect, useRef } from "react";
import { actions } from "../store";

/** A modal dialog: Escape and the Close button close it; keys typed inside
 * do not reach the window's shortcuts. */
export function Dialog({
  title,
  children,
  footer,
  width = 520,
}: {
  title: string;
  children: ReactNode;
  footer?: ReactNode;
  width?: number;
}) {
  const ref = useRef<HTMLDivElement>(null);
  useEffect(() => {
    const first = ref.current?.querySelector<HTMLElement>("input, select, textarea, button");
    first?.focus();
  }, []);
  return (
    <div className="fixed inset-0 z-20 flex items-center justify-center bg-black/30">
      <div
        ref={ref}
        role="dialog"
        aria-modal="true"
        aria-label={title}
        className="flex max-h-[90%] flex-col rounded border border-neutral-300 bg-neutral-50 text-[13px] text-neutral-900 shadow-xl dark:border-neutral-600 dark:bg-neutral-800 dark:text-neutral-100"
        style={{ width: `min(${width}px, 95vw)` }}
        onKeyDown={(e) => {
          e.stopPropagation();
          if (e.key === "Escape") {
            e.preventDefault();
            actions.openDialog(null);
          }
        }}
      >
        <div className="border-b border-neutral-300 px-3 py-2 font-medium dark:border-neutral-600">{title}</div>
        <div className="min-h-0 flex-1 overflow-auto p-3">{children}</div>
        <div className="flex justify-end gap-2 border-t border-neutral-300 px-3 py-2 dark:border-neutral-600">
          {footer}
          <Button onClick={() => actions.openDialog(null)}>{footer ? "Cancel" : "Close"}</Button>
        </div>
      </div>
    </div>
  );
}

export function Button({
  children,
  onClick,
  primary,
  disabled,
  title,
}: {
  children: ReactNode;
  onClick: () => void;
  primary?: boolean;
  disabled?: boolean;
  title?: string;
}) {
  return (
    <button
      type="button"
      title={title}
      disabled={disabled}
      onClick={onClick}
      className={`h-7 min-w-20 rounded border px-3 disabled:opacity-40 ${
        primary
          ? "border-blue-600 bg-blue-600 text-white hover:bg-blue-700"
          : "border-neutral-300 bg-white hover:bg-neutral-100 dark:border-neutral-600 dark:bg-neutral-900 dark:hover:bg-neutral-700"
      }`}
    >
      {children}
    </button>
  );
}

const INPUT =
  "h-7 w-full rounded border border-neutral-300 bg-white px-2 outline-none focus:border-blue-500 dark:border-neutral-600 dark:bg-neutral-900";

export function Field({
  label,
  value,
  onChange,
  placeholder,
  onKeyDown,
}: {
  label: string;
  value: string;
  onChange: (v: string) => void;
  placeholder?: string | undefined;
  onKeyDown?: (e: React.KeyboardEvent<HTMLInputElement>) => void;
}) {
  return (
    <label className="flex flex-col gap-0.5">
      <span>{label}</span>
      <input
        className={INPUT}
        spellCheck={false}
        value={value}
        placeholder={placeholder}
        onChange={(e) => onChange(e.target.value)}
        onKeyDown={onKeyDown}
      />
    </label>
  );
}

export function Check({ label, checked, onChange }: { label: string; checked: boolean; onChange: (v: boolean) => void }) {
  return (
    <label className="flex items-center gap-1.5">
      <input type="checkbox" checked={checked} onChange={(e) => onChange(e.target.checked)} />
      <span>{label}</span>
    </label>
  );
}

export function Select<T extends string>({
  label,
  value,
  options,
  onChange,
}: {
  label: string;
  value: T;
  options: { value: T; label: string }[];
  onChange: (v: T) => void;
}) {
  return (
    <label className="flex flex-col gap-0.5">
      <span>{label}</span>
      <select className={INPUT} value={value} onChange={(e) => onChange(e.target.value as T)}>
        {options.map((o) => (
          <option key={o.value} value={o.value}>
            {o.label}
          </option>
        ))}
      </select>
    </label>
  );
}
