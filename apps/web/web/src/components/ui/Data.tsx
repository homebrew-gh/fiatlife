import clsx from "clsx";
import type { ReactNode } from "react";

export type Column = { label: string; /** Lines up as a figure. */ num?: boolean; /** Left out on a narrow window; its cells need `max-sm:hidden` too. */ wide?: boolean };

/** A table with its headings. Rows are the caller's own `<tr>`s. */
export function DataTable({ label, columns, children }: { label: string; columns: Column[]; children: ReactNode }) {
  return (
    <div className="overflow-x-auto -mx-2">
      <table className="data-table" aria-label={label}>
        <thead>
          <tr>
            {columns.map((c) => (
              <th key={c.label} scope="col" className={clsx(c.wide && "max-sm:hidden")} style={c.num ? { textAlign: "right" } : undefined}>{c.label}</th>
            ))}
          </tr>
        </thead>
        <tbody>{children}</tbody>
      </table>
    </div>
  );
}

/** Names on the left, figures on the right. */
export function StatList({ rows }: { rows: { label: string; value: ReactNode; detail?: string }[] }) {
  return (
    <dl className="divide-y divide-[var(--fl-chart-grid)]">
      {rows.map((r) => (
        <div key={r.label} className="flex items-baseline justify-between gap-3 py-2">
          <dt className="text-muted">
            {r.label}
            {r.detail ? <span className="block text-xs">{r.detail}</span> : null}
          </dt>
          <dd className="font-semibold tabular-nums text-right">{r.value}</dd>
        </div>
      ))}
    </dl>
  );
}

export function Slider({ id, label, text, value, min = 0, max, step, onChange }: { id: string; label: string; text: string; value: number; min?: number; max: number; step: number; onChange: (n: number) => void }) {
  return (
    <div>
      <label htmlFor={id} className="flex items-baseline justify-between gap-3">
        <span>{label}</span>
        <span className="text-lg font-semibold tabular-nums">{text}</span>
      </label>
      <input id={id} type="range" className="w-full h-9" style={{ accentColor: "var(--fl-chart-1)" }} min={min} max={max} step={step} value={value} aria-valuetext={text} onChange={(e) => onChange(Number(e.target.value))} />
    </div>
  );
}
