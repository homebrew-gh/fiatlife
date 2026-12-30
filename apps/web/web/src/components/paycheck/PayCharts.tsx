import { entryOvertimeHours, isBonusCheck, type PaycheckLogEntry, type SalaryConfig } from "../../lib/salary";
import { formatUsd } from "../../lib/format";
import { BarChart } from "../charts/BarChart";
import { dayName } from "../networth/NetWorthChart";

const REGULAR = "color-mix(in srgb, var(--fl-chart-1) 45%, var(--fl-surface))";

/** The take-home of each logged paycheck in a year. */
export function YearOfPay({ logs, year, config }: { logs: PaycheckLogEntry[]; year: number; config: SalaryConfig }) {
  const days = [...logs].sort((a, b) => a.payDate - b.payDate);
  if (days.length === 0) return <p className="text-sm text-muted">No paychecks logged in {year}.</p>;
  const overtime = days.some((d) => entryOvertimeHours(d) > 0);
  // The latest raise of the year: more than one would crowd the chart.
  const raise = (config.payRateHistory ?? [])
    .filter((r) => new Date(r.effectiveDate).getFullYear() === year)
    .sort((a, b) => b.effectiveDate - a.effectiveDate)[0];
  const from = raise ? days.findIndex((d) => d.payDate >= new Date(raise.effectiveDate).setHours(0, 0, 0, 0)) : -1;
  const to = raise?.annualSalary ? `${formatUsd(raise.annualSalary)} a year` : raise?.hourlyRate ? `${formatUsd(raise.hourlyRate)} an hour` : "";
  return (
    <>
      <BarChart
        label={`Take-home of each paycheck in ${year}`}
        height={230}
        scale
        mark={from > 0 && to ? { index: from, label: `Raise to ${to}` } : undefined}
        bars={days.map((d, i) => {
          const hours = entryOvertimeHours(d);
          const month = new Date(d.payDate).getMonth();
          return {
            value: d.netPay,
            name: dayName(d.payDate, true),
            tick: i === 0 || new Date(days[i - 1]!.payDate).getMonth() !== month ? new Date(d.payDate).toLocaleDateString("en-US", { month: "short" }) : undefined,
            color: overtime && hours > 0 ? "var(--fl-chart-1)" : REGULAR,
            detail: [...(isBonusCheck(d) ? ["Bonus check"] : []), `${formatUsd(d.grossPay)} gross`, ...(hours > 0 ? [`${hours} overtime hours`] : [])],
          };
        })}
      />
      {overtime ? (
        <ul className="flex gap-5 text-sm text-muted">
          <li className="flex items-center gap-2"><span aria-hidden className="h-2.5 w-2.5 rounded-sm" style={{ background: "var(--fl-chart-1)" }} />With overtime</li>
          <li className="flex items-center gap-2"><span aria-hidden className="h-2.5 w-2.5 rounded-sm" style={{ background: REGULAR }} />Regular hours</li>
        </ul>
      ) : null}
    </>
  );
}
