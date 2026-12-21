import { formatUsd } from "../../lib/format";
import { computeMonthlyTakeHome, formatIsoDate, logsForYear, type SalaryConfig } from "../../lib/salary";
import { useSalaryData } from "../../lib/salaryData";
import { useView } from "../../lib/view";
import { HeroCard, PageHeader } from "../ui";

type Row = { id: string; name: string; pay: SalaryConfig | null };

/** Everyone's pay side by side, or another person's: only what each of them shares, and only to read. */
export function HouseholdPay() {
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

  return (
    <div className="space-y-5">
      <PageHeader title="Paycheck" back={{ to: "/app", label: "Home" }} description="What each person shares of their pay." />
      {loading ? <p className="text-muted text-sm">Loading paycheck data…</p> : null}
      <HeroCard>
        <p className="text-xs tracking-wider text-muted font-medium">Take-home this month</p>
        <p className="money text-3xl mt-1">{formatUsd(total("month"))}</p>
      </HeroCard>
      <section className="card p-5 overflow-x-auto">
        <table className="w-full text-sm text-left">
          <thead className="text-muted">
            <tr>
              <th className="font-normal py-1">Person</th>
              <th className="font-normal py-1 text-right">This month</th>
              <th className="font-normal py-1 text-right">{year} gross</th>
              <th className="font-normal py-1 text-right">{year} take-home</th>
            </tr>
          </thead>
          <tbody>
            {figures.map((f) => (
              <tr key={f.id} className="border-t border-outline/50">
                <td className="py-2">{f.name}</td>
                {f.shared ? (
                  <>
                    <td className="py-2 text-right money">{formatUsd(f.month)}</td>
                    <td className="py-2 text-right money">{formatUsd(f.gross)}</td>
                    <td className="py-2 text-right money">{formatUsd(f.net)}</td>
                  </>
                ) : (
                  <td className="py-2 text-right text-muted" colSpan={3}>
                    Nothing shared
                  </td>
                )}
              </tr>
            ))}
          </tbody>
        </table>
        <p className="text-xs text-muted mt-2">Yearly figures come from logged paychecks.</p>
      </section>
      {person != null && figures[0]?.logs.length ? (
        <section className="card p-5">
          <h2 className="section-title">Logged paychecks</h2>
          <ul className="mt-2">
            {[...figures[0].logs]
              .sort((a, b) => b.payDate - a.payDate)
              .map((l) => (
                <li key={l.id} className="flex justify-between gap-3 py-2 divider-line last:border-0 text-sm">
                  <span>{formatIsoDate(l.payDate)}</span>
                  <span className="money">{formatUsd(l.netPay)}</span>
                </li>
              ))}
          </ul>
        </section>
      ) : null}
      {person == null && me ? (
        <button type="button" className="btn-primary" onClick={() => show(me.id)}>
          Open my paychecks
        </button>
      ) : null}
    </div>
  );
}
