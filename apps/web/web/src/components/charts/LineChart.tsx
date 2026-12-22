import { useEffect, useMemo, useRef, useState, type PointerEvent } from "react";
import { formatUsd } from "../../lib/format";

export type ChartSeries = {
  name: string;
  values: (number | null)[];
  /** A CSS color, normally one of the `--fl-chart-*` tokens. */
  color: string;
  /** Holds each value until the next one, as a balance does. */
  step?: boolean;
  fill?: boolean;
};
export type ChartMark = { index: number; series?: number; label?: string; color?: string; below?: boolean };

type Props = {
  /** Says what the chart shows, for a screen reader. */
  label: string;
  series: ChartSeries[];
  /** What each position is, e.g. "Dec 21": the tooltip's title. */
  names: string[];
  ticks: { index: number; label: string }[];
  height?: number;
  /** Dashed level lines, such as a target. */
  levels?: { value: number; label: string }[];
  marks?: ChartMark[];
  /** Start the scale at zero (or below, when a value is). */
  fromZero?: boolean;
  /** More lines for the tooltip at a position. */
  detail?: (index: number) => string[];
};

/** Up to five round steps covering `lo` to `hi`. */
export function niceTicks(lo: number, hi: number, count = 4): number[] {
  if (!(hi > lo)) {
    const pad = Math.max(1, Math.abs(hi) * 0.02);
    lo -= pad;
    hi += pad;
  }
  const raw = (hi - lo) / count;
  const power = 10 ** Math.floor(Math.log10(raw));
  const step = [1, 2, 2.5, 5, 10].map((m) => m * power).find((s) => s >= raw * 0.999) ?? 10 * power;
  const out: number[] = [];
  for (let k = Math.floor(lo / step + 1e-9); ; k++) {
    out.push(k * step);
    if (k * step >= hi - step * 1e-9) return out;
  }
}

/** `$1,250`, `$12.5K`, `$1.2M`: short enough for an axis whose steps are `step` apart. */
export function axisUsd(v: number, step = Infinity): string {
  const a = Math.abs(v);
  const sign = v < 0 ? "-" : "";
  const cut = (n: number, unit: number, letter: string) => {
    const places = step === Infinity || step % unit === 0 ? 0 : step % (unit / 10) === 0 ? 1 : 2;
    return `${sign}$${Number((n / unit).toFixed(places))}${letter}`;
  };
  if (a >= 1e6) return cut(a, 1e6, "M");
  if (a >= 1e4) return cut(a, 1e3, "K");
  return `${sign}$${a.toLocaleString("en-US", { maximumFractionDigits: 2 })}`;
}

/** The width the chart has, so its text stays the size of the page's. */
export function useWidth<T extends HTMLElement>() {
  const ref = useRef<T>(null);
  const [width, setWidth] = useState(0);
  useEffect(() => {
    const el = ref.current;
    if (!el) return;
    const seen = new ResizeObserver(() => setWidth(el.clientWidth));
    seen.observe(el);
    setWidth(el.clientWidth);
    return () => seen.disconnect();
  }, []);
  return [ref, width] as const;
}

export function LineChart({ label, series, names, ticks, height = 240, levels = [], marks = [], fromZero, detail }: Props) {
  const [ref, width] = useWidth<HTMLDivElement>();
  const [at, setAt] = useState<number | null>(null);
  const count = names.length;

  const scale = useMemo(() => {
    const all = [...series.flatMap((s) => s.values.filter((v): v is number => v != null)), ...levels.map((l) => l.value)];
    const lo = Math.min(...all, ...(fromZero ? [0] : []));
    const hi = Math.max(...all, ...(fromZero ? [0] : []));
    return all.length ? niceTicks(lo, hi) : [0, 1];
  }, [series, levels, fromZero]);
  const step = scale[1]! - scale[0]!;
  const axis = scale.map((t) => axisUsd(t, step));

  const left = Math.max(...axis.map((t) => t.length)) * 7 + 12;
  const right = 14;
  const top = 18;
  const bottom = 26;
  const x = (i: number) => left + ((Math.max(width, 160) - left - right) * i) / Math.max(1, count - 1);
  const y = (v: number) => top + (height - top - bottom) * (1 - (v - scale[0]!) / (scale[scale.length - 1]! - scale[0]!));

  // Labels that would run into the one before, or into the last, are left out.
  const lastTick = ticks[ticks.length - 1];
  let end = -Infinity;
  const fitting = ticks.filter((t) => {
    if (t !== lastTick && (x(t.index) - end < 52 || x(lastTick!.index) - x(t.index) < 72)) return false;
    end = x(t.index) + (t.index === 0 ? 20 : 0);
    return true;
  });

  const path = (s: ChartSeries) => {
    let d = "";
    let open = false;
    s.values.forEach((v, i) => {
      if (v == null) open = false;
      else {
        d += !open ? `M${x(i).toFixed(1)} ${y(v).toFixed(1)}` : s.step ? `H${x(i).toFixed(1)}V${y(v).toFixed(1)}` : `L${x(i).toFixed(1)} ${y(v).toFixed(1)}`;
        open = true;
      }
    });
    return d;
  };

  const move = (e: PointerEvent<HTMLDivElement>) => {
    const px = e.clientX - e.currentTarget.getBoundingClientRect().left;
    const i = Math.round(((px - left) / (width - left - right)) * Math.max(1, count - 1));
    setAt(Math.min(count - 1, Math.max(0, i)));
  };
  const shown = at != null && at < count ? at : null;
  const base = y(Math.max(scale[0]!, Math.min(0, scale[scale.length - 1]!)));

  return (
    <div ref={ref} className="relative w-full" style={{ height }} onPointerMove={move} onPointerDown={move} onPointerLeave={() => setAt(null)}>
      {width > 0 ? (
        <svg role="img" aria-label={label} width={width} height={height} className="block text-xs">
          {scale.map((t, i) => (
            <g key={t}>
              <line x1={left} x2={width - right} y1={y(t)} y2={y(t)} stroke="var(--fl-chart-grid)" />
              <text x={left - 8} y={y(t) + 4} textAnchor="end" fill="var(--fl-on-surface-variant)">{axis[i]}</text>
            </g>
          ))}
          {fitting.map((t) => (
            <text key={t.index} x={x(t.index)} y={height - 6} textAnchor={t.index === 0 ? "start" : t.index === count - 1 ? "end" : "middle"} fill="var(--fl-on-surface-variant)">
              {t.label}
            </text>
          ))}
          {levels.map((l) => (
            <g key={l.label}>
              <line x1={left} x2={width - right} y1={y(l.value)} y2={y(l.value)} stroke="var(--fl-on-surface-variant)" strokeWidth={1.5} strokeDasharray="6 4" />
              <text x={width - right} y={y(l.value) + 15} textAnchor="end" fill="var(--fl-on-surface-variant)">{l.label}</text>
            </g>
          ))}
          {series.map((s) => (
            <g key={s.name}>
              {s.fill ? <path d={`${path(s)}V${base}H${x(s.values.findIndex((v) => v != null))}Z`} fill={s.color} opacity={0.1} /> : null}
              <path d={path(s)} fill="none" stroke={s.color} strokeWidth={2} strokeLinejoin="round" strokeLinecap="round" />
            </g>
          ))}
          {marks.map((m) => {
            const s = series[m.series ?? 0]!;
            const v = s.values[m.index];
            if (v == null) return null;
            // Text near an edge turns inward.
            const wide = (m.label?.length ?? 0) * 3.5;
            const cx = Math.min(width - right - wide, Math.max(left + wide, x(m.index)));
            return (
              <g key={`${m.index}-${m.label ?? ""}`}>
                <circle cx={x(m.index)} cy={y(v)} r={5} fill={m.color ?? s.color} stroke="var(--fl-surface)" strokeWidth={2} />
                {m.label ? (
                  <text x={cx} y={y(v) + (m.below ? 20 : -11)} textAnchor="middle" fill="var(--fl-on-surface)" fontWeight={m.below ? 600 : 400}>{m.label}</text>
                ) : null}
              </g>
            );
          })}
          {shown != null ? (
            <g pointerEvents="none">
              <line x1={x(shown)} x2={x(shown)} y1={top} y2={height - bottom} stroke="var(--fl-on-surface-variant)" />
              {series.map((s) => (s.values[shown] == null ? null : <circle key={s.name} cx={x(shown)} cy={y(s.values[shown]!)} r={4} fill={s.color} stroke="var(--fl-surface)" strokeWidth={2} />))}
            </g>
          ) : null}
        </svg>
      ) : null}
      {shown != null ? (
        <div
          className="card pointer-events-none absolute top-1 z-10 px-3 py-2 text-xs whitespace-nowrap"
          style={x(shown) > width / 2 ? { right: width - x(shown) + 10 } : { left: x(shown) + 10 }}
        >
          <p className="text-muted">{names[shown]}</p>
          {series.map((s) =>
            s.values[shown] == null ? null : (
              <p key={s.name} className="flex items-center gap-2 font-medium">
                <span aria-hidden className="h-2 w-2 rounded-sm" style={{ background: s.color }} />
                {series.length > 1 ? `${s.name} ` : ""}
                <span className="font-mono">{formatUsd(s.values[shown]!)}</span>
              </p>
            ),
          )}
          {detail?.(shown).map((t, i) => <p key={i} className="text-muted">{t}</p>)}
        </div>
      ) : null}
    </div>
  );
}
