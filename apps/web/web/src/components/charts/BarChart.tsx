import { useState } from "react";
import { formatUsd } from "../../lib/format";
import { axisUsd, niceTicks, useWidth } from "./LineChart";

export type ChartBar = {
  value: number;
  /** The tooltip's title, e.g. "December 2026". */
  name: string;
  /** Below the bar, where there's room. */
  tick?: string;
  color?: string;
  /** Written above the bar. */
  label?: string;
  /** More lines for the tooltip. */
  detail?: string[];
};

type Props = {
  /** Says what the chart shows, for a screen reader. */
  label: string;
  bars: ChartBar[];
  height?: number;
  /** Dollar lines behind the bars. Without them, label the bars that matter. */
  scale?: boolean;
  /** The top of the scale, to compare charts side by side. */
  max?: number;
  /** An upright line before a bar, such as a raise. */
  mark?: { index: number; label: string };
};

export function BarChart({ label, bars, height = 150, scale, max, mark }: Props) {
  const [ref, width] = useWidth<HTMLDivElement>();
  const [at, setAt] = useState<number | null>(null);
  const highest = Math.max(max ?? 0, ...bars.map((b) => b.value), 1);
  const ticks = scale ? niceTicks(0, highest) : [0, highest];
  const step = ticks[1]! - ticks[0]!;
  const axis = ticks.map((t) => axisUsd(t, step));
  const left = scale ? Math.max(...axis.map((t) => t.length)) * 7 + 12 : 0;
  const top = scale && !mark ? 10 : 22;
  const bottom = 22;
  const slot = Math.max(0, width - left) / Math.max(1, bars.length);
  const wide = Math.min(44, Math.max(2, slot - Math.max(2, slot * 0.25)));
  const y = (v: number) => top + (height - top - bottom) * (1 - v / ticks[ticks.length - 1]!);
  const middle = (i: number) => left + slot * (i + 0.5);

  let end = -Infinity;
  const named = bars.map((b, i) => {
    if (!b.tick) return false;
    const half = b.tick.length * 3.5;
    if (middle(i) - half < end + 6) return false;
    end = middle(i) + half;
    return true;
  });
  const shown = at != null ? bars[at] : undefined;

  return (
    <div
      ref={ref}
      className="relative w-full"
      style={{ height }}
      onPointerLeave={() => setAt(null)}
      onPointerMove={(e) => {
        const i = Math.floor((e.clientX - e.currentTarget.getBoundingClientRect().left - left) / slot);
        setAt(i >= 0 && i < bars.length ? i : null);
      }}
    >
      {width > 0 ? (
        <svg role="img" aria-label={label} width={width} height={height} className="block text-xs">
          {scale
            ? ticks.map((t, i) => (
                <g key={t}>
                  <line x1={left} x2={width} y1={y(t)} y2={y(t)} stroke="var(--fl-chart-grid)" />
                  <text x={left - 8} y={y(t) + 4} textAnchor="end" fill="var(--fl-on-surface-variant)">{axis[i]}</text>
                </g>
              ))
            : <line x1={0} x2={width} y1={y(0)} y2={y(0)} stroke="var(--fl-outline)" />}
          {bars.map((b, i) => {
            const h = y(0) - y(Math.max(0, b.value));
            const r = Math.min(4, h, wide / 2);
            const x = middle(i) - wide / 2;
            return (
              <g key={i}>
                {h > 0 ? <path d={`M${x} ${y(0)}v${-(h - r)}q0 ${-r} ${r} ${-r}h${wide - 2 * r}q${r} 0 ${r} ${r}v${h - r}z`} fill={b.color ?? "var(--fl-chart-1)"} opacity={at == null || at === i ? 1 : 0.6} /> : null}
                {b.label ? <text x={middle(i)} y={y(b.value) - 6} textAnchor="middle" fontWeight={600} fill="var(--fl-on-surface)">{b.label}</text> : null}
                {named[i] ? <text x={middle(i)} y={height - 5} textAnchor="middle" fill="var(--fl-on-surface-variant)">{b.tick}</text> : null}
              </g>
            );
          })}
          {mark ? (
            <g>
              <line x1={left + slot * mark.index} x2={left + slot * mark.index} y1={4} y2={y(0)} stroke="var(--fl-on-surface-variant)" strokeWidth={1.5} strokeDasharray="6 4" />
              <text x={left + slot * mark.index + (mark.index > bars.length / 2 ? -6 : 6)} y={13} textAnchor={mark.index > bars.length / 2 ? "end" : "start"} fill="var(--fl-on-surface)">{mark.label}</text>
            </g>
          ) : null}
        </svg>
      ) : null}
      {shown ? (
        <div className="card pointer-events-none absolute top-0 z-10 px-3 py-2 text-xs whitespace-nowrap" style={middle(at!) > width / 2 ? { right: width - middle(at!) + slot / 2 + 6 } : { left: middle(at!) + slot / 2 + 6 }}>
          <p className="text-muted">{shown.name}</p>
          <p className="font-mono font-medium">{formatUsd(shown.value)}</p>
          {shown.detail?.map((t) => <p key={t} className="text-muted">{t}</p>)}
        </div>
      ) : null}
    </div>
  );
}
