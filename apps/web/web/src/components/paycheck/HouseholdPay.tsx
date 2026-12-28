import type { ReactNode } from "react";
import { formatUsd } from "../../lib/format";
import { computeMonthlyTakeHome, logsForYear, type SalaryConfig } from "../../lib/salary";
import { useSalaryData } from "../../lib/salaryData";
import { useView } from "../../lib/view";
import { dayName } from "../networth/NetWorthChart";
import { DataTable, PageHeader, Panel } from "../ui";
import { YearOfPay } from "./PayCharts";

type Row = { id: string; name: string; pay: SalaryConfig | null };

/** Everyone's pay side by side, or another person's: only what each of them shares, and only to read. */
export function HouseholdPay({ review }: { /** The viewer's own paychecks still to log. */ review?: ReactNode }) {
  const { person, people, show, othersPay } = useView();
  const { config, loading } = useSalaryData();
  const now = Date.now();
  const year = new Date(now).getFullYear();

  const rows: Row[] = people
    .map((p) => {
      const other = othersPay.find((o) => o.userId === p.id);
      return { ...p, pay: other ? other.pay : config };
    })
    .filter((r) => person == null || r.id === person);
  const me = people.find((p) => !othersPay.some((o) => o.userId === p.id));

  const figures = rows.map(({ id, name, pay }) => {
    const logs = pay ? logsForYear(pay, year) : [];
    const sum = (of: "grossPay" | "netPay") => logs.reduce((n, l) => n + l[of], 0);
    return { id, name, shared: pay != null, logs, month: pay ? computeMonthlyTakeHome(pay, now, now).totalTakeHome : 0, gross: sum("grossPay"), net: sum("netPay") };
  });
  const total = (of: "month" | "gross" | "net") => figures.reduce((n, f) => n + f[of], 0);

  const one = person != null ? rows[0] : undefined;
  return (
    <div className="space-y-5">
      <PageHeader title="Paycheck" description="What each person shares of their pay." actions={person == null && me ? <button type="button" className="btn-primary text-sm" onClick={() => show(me.id)}>Open my paychecks</button> : null} />
      {loading ? <p className="text-muted text-sm">Loading paycheck data…</p> : null}
      {review}
      <Panel title="Take-home this month" right={<span className="text-2xl font-semibold tabular-nums">{formatUsd(total("month"))}</span>} note="Yearly figures come from logged paychecks.">
        <DataTable label="Pay by person" columns={[{ label: "Person" }, { label: "This month", num: true }, { label: `${year} gross`, num: true, wide: true }, { label: `${year} take-home`, num: true }]}>
          {figures.map((f) => (
            <tr key={f.id}>
              <td className="font-medium">{f.name}</td>
              {f.shared ? (
                <>
                  <td className="num">{formatUsd(f.month)}</td>
                  <td className="num max-sm:hidden">{formatUsd(f.gross)}</td>
                  <td className="num">{formatUsd(f.net)}</td>
                </>
              ) : (
                <td className="text-right text-muted" colSpan={3}>Nothing shared</td>
              )}
            </tr>
          ))}
        </DataTable>
      </Panel>
      {one?.pay && figures[0]?.logs.length ? (
        <>
          <Panel title={`Every paycheck in ${year}`}>
            <YearOfPay logs={figures[0].logs} year={year} config={one.pay} />
          </Panel>
          <Panel title="Logged paychecks">
            <DataTable label="Logged paychecks" columns={[{ label: "Payday" }, { label: "Gross", num: true }, { label: "Take-home", num: true }]}>
              {figures[0].logs.map((l) => (
                <tr key={l.id}>
                  <td className="font-medium">{dayName(l.payDate)}</td>
                  <td className="num">{formatUsd(l.grossPay)}</td>
                  <td className="num">{formatUsd(l.netPay)}</td>
                </tr>
              ))}
            </DataTable>
          </Panel>
        </>
      ) : null}
    </div>
  );
}
