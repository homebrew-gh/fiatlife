import { LineChart } from "../charts/LineChart";
import type { NetWorthHistory } from "../../lib/netWorthHistory";

export function dayName(ms: number, year = false): string {
  return new Date(ms).toLocaleDateString("en-US", { month: "short", day: "numeric", ...(year ? { year: "numeric" } : {}) });
}

/** Evenly spread ticks, first and last included. */
export function spread(count: number, wanted: number): number[] {
  const n = Math.min(wanted, count);
  return n < 2 ? [0] : [...new Set(Array.from({ length: n }, (_, i) => Math.round((i * (count - 1)) / (n - 1))))];
}

export function NetWorthChart({ history, height, ticks = 4 }: { history: NetWorthHistory; height?: number; ticks?: number }) {
  const { days } = history;
  if (days.length < 2) {
    return <p className="text-sm text-muted">Your server saves one point a day, starting today. The line shows up tomorrow.</p>;
  }
  return (
    <LineChart
      label={`Net worth from ${dayName(days[0]!.date, true)} to today`}
      height={height}
      names={days.map((d) => dayName(d.date, true))}
      series={[{ name: "Net worth", values: days.map((d) => d.total), color: "var(--fl-chart-1)" }]}
      marks={[{ index: days.length - 1 }]}
      ticks={spread(days.length, ticks).map((index) => ({ index, label: index === days.length - 1 ? "Today" : dayName(days[index]!.date) }))}
    />
  );
}
