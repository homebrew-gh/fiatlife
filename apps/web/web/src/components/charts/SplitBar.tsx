import { formatUsd } from "../../lib/format";

export type Part = { label: string; value: number; color: string; /** Text on the color. */ ink?: string };

/** One whole split into its parts, each named and given in full below the bar. */
export function SplitBar({ parts, list }: { parts: Part[]; /** One part a line instead of side by side. */ list?: boolean }) {
  const shown = parts.filter((p) => p.value > 0);
  const total = shown.reduce((sum, p) => sum + p.value, 0);
  if (total <= 0) return null;
  return (
    <div className="space-y-3">
      <div className="flex gap-0.5 h-7" aria-hidden>
        {shown.map((p) => (
          <div key={p.label} title={`${p.label}: ${formatUsd(p.value)}`} className="rounded min-w-[3px]" style={{ flex: `${p.value / total} 1 0`, background: p.color }} />
        ))}
      </div>
      <ul className={list ? "text-sm" : "flex flex-wrap gap-x-7 gap-y-1.5 text-sm"}>
        {shown.map((p) => (
          <li key={p.label} className={list ? "flex items-center gap-2 py-1.5" : "flex items-center gap-2"}>
            <span aria-hidden className="h-2.5 w-2.5 rounded-sm shrink-0" style={{ background: p.color }} />
            <span className={list ? "flex-1 min-w-0 truncate" : "text-muted"}>{p.label}</span>
            <span className="font-mono tabular-nums">{formatUsd(p.value)}</span>
          </li>
        ))}
      </ul>
    </div>
  );
}
