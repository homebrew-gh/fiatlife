import { useMemo, useState, type FormEvent, type ReactNode } from "react";
import { Link } from "react-router-dom";
import clsx from "clsx";
import { LineChart } from "../../components/charts/LineChart";
import { SplitBar } from "../../components/charts/SplitBar";
import { AddFirstBill } from "../../components/bills/AddFirstBill";
import { NetWorthChart, dayName } from "../../components/networth/NetWorthChart";
import { EmptyState, ErrorBanner, PageHeader, Panel } from "../../components/ui";
import { useAppSettingsData } from "../../lib/appSettingsData";
import { bankAccountType } from "../../lib/bankAccount";
import { useBillsData } from "../../lib/billsData";
import { SAVINGS_CATEGORY_KEY } from "../../lib/budget";
import { useBudgetData } from "../../lib/budgetData";
import { computeDashboardState } from "../../lib/dashboard";
import { buildForecast, type Forecast } from "../../lib/forecast";
import { formatUsd } from "../../lib/format";
import { goalProgressPercent } from "../../lib/goal";
import { useGoalsData } from "../../lib/goalsData";
import { useHouseholdBudget } from "../../lib/householdBudget";
import { changeOver, useNetWorthHistory } from "../../lib/netWorthHistory";
import { calculatePaycheck, type SalaryConfig } from "../../lib/salary";
import { useSalaryData } from "../../lib/salaryData";
import { useSpendingData } from "../../lib/spendingData";
import { pace, periodDays, useTransactions, type Txn } from "../../lib/transactions";
import { useAccounts } from "../../lib/useAccounts";
import { useGettingStarted } from "../../lib/useGettingStarted";
import { useNow } from "../../lib/useNow";
import { billId, recordId, useShown, useView } from "../../lib/view";
import { GettingStartedCard } from "../../server/GettingStartedCard";
import { useHousehold } from "../../server/SessionContext";

/** Whether anyone has filled in their pay. */
const hasPay = (c: SalaryConfig) => c.hourlyRate > 0 || (c.annualSalary ?? 0) > 0;

export function DashboardTab() {
  const now = useNow();
  const billsData = useBillsData();
  const goalsData = useGoalsData();
  const salary = useSalaryData();
  const budget = useBudgetData();
  const { settings } = useAppSettingsData();
  const accounts = useAccounts();
  const { person, mine, othersPay, owner } = useView();
  const bills = useShown("bill", billsData.bills, billId);
  const goals = useShown("goal", goalsData.goals, recordId);
  const { summary: budgetSummary } = useHouseholdBudget();
  const { household } = useHousehold();
  const started = useGettingStarted(household.role !== "reader");
  const [refreshing, setRefreshing] = useState(false);

  // Whose pay the page counts: mine, what the others share, or both.
  const myPay = person == null || mine ? salary.config : null;
  const others = useMemo(() => othersPay.filter((o) => o.pay && hasPay(o.pay) && (person == null || o.userId === person)), [othersPay, person]);

  const dash = useMemo(
    () =>
      computeDashboardState({
        salary: myPay && hasPay(myPay) ? myPay : null,
        calculation: myPay && hasPay(myPay) ? calculatePaycheck(myPay) : null,
        bills,
        goals,
        // A bill may be for someone else's account: its amount comes from the account either way.
        creditAccounts: accounts.allDebts,
        othersPay: others.flatMap((o) => o.pay ?? []),
        now,
      }),
    [myPay, bills, goals, accounts.allDebts, others, now],
  );

  const forecast = useMemo(() => {
    // Someone's pay counts only when the account it lands in does.
    const lands = (user: string) =>
      accounts.bankAccounts.some((a) => {
        const whose = owner("bank_account", a.id);
        return bankAccountType(a) === "CHECKING" && (whose === undefined || whose === user);
      });
    return buildForecast({
      bankAccounts: accounts.bankAccounts,
      bills: bills.map((b) => b.bill),
      creditAccounts: accounts.debts,
      pays: [
        ...(myPay && hasPay(myPay) ? [{ pay: myPay }] : []),
        ...others.filter((o) => lands(o.userId)).map((o) => ({ name: o.name, pay: o.pay! })),
      ],
      now,
    });
  }, [accounts.bankAccounts, accounts.debts, bills, myPay, others, owner, now]);

  const history = useNetWorthHistory(365, person, accounts.netWorth.total);
  const change = history && changeOver(history.days.map((d) => d.total));
  const bank = useSpendingData();
  const { list: purchases } = useTransactions(periodDays("last", now).from, periodDays("this", now).to, person, bank.version);
  const cushion = Number(settings.flags.cushion ?? "") || 0;

  const loading = billsData.loading || salary.loading || goalsData.loading || budget.loading || accounts.loading;
  const error = billsData.error ?? salary.error ?? goalsData.error ?? budget.error ?? accounts.error;
  const hasData = dash.hasData || accounts.netWorth.hasData;

  const onRefresh = async () => {
    setRefreshing(true);
    try {
      await Promise.all([billsData.reload(), salary.reload(), goalsData.reload(), budget.reload(), accounts.reload()]);
    } finally {
      setRefreshing(false);
    }
  };

  const looks: Look[] = [];
  if (dash.overdueBillCount > 0) {
    looks.push({ to: "/app/bills", title: `${dash.overdueBillCount} bill${dash.overdueBillCount === 1 ? " is" : "s are"} past due`, detail: "Pay, or mark as paid if already done.", bad: true });
  }
  const paid = purchases?.filter((t) => t.suggestedBill) ?? [];
  if (paid.length > 0) {
    looks.push({ to: "/app/spending", title: paid.length === 1 ? `${paid[0]!.suggestedBill!.name} looks paid` : `${paid.length} bills look paid`, detail: "Check the payment in Spending, then mark it." });
  }
  const prices = purchases?.filter((t) => t.oldPrice != null) ?? [];
  if (prices.length > 0) {
    const [t] = prices;
    const name = bills.find((b) => b.bill.id === t!.billId)?.bill.name ?? t!.name;
    looks.push({
      to: "/app/spending",
      title: prices.length === 1 ? `${name} has a new price` : `${prices.length} bills have a new price`,
      detail: prices.length === 1 ? `${formatUsd(Math.abs(t!.amount))}, was ${formatUsd(t!.oldPrice!)}. Update the bill in Spending.` : "Update the bills in Spending.",
    });
  }
  const unsorted = purchases?.filter((t) => t.category == null).length ?? 0;
  if (unsorted > 0) {
    looks.push({ to: "/app/spending", title: `${unsorted} transaction${unsorted === 1 ? " needs" : "s need"} a category`, detail: "From this month and last." });
  }
  if (forecast && forecast.low.balance < Math.max(0, cushion)) {
    looks.push({
      to: "/app/bills",
      title: forecast.low.balance < 0 ? "Checking may run out" : "Checking dips below your cushion",
      detail: `${formatUsd(forecast.low.balance)} expected on ${dayName(forecast.low.date)}.`,
      bad: forecast.low.balance < 0,
    });
  }
  if (dash.missingPaycheckCount > 0 && myPay) {
    looks.push({ to: "/app/paycheck", title: dash.missingPaycheckCount === 1 ? "A paycheck isn't logged" : `${dash.missingPaycheckCount} paychecks aren't logged`, detail: "Logged paychecks make the year's figures exact." });
  }
  for (const row of [...budgetSummary.variableRows, ...budgetSummary.personalRows]) {
    if (row.target > 0 && row.actual > row.target) looks.push({ to: "/app/spending", title: `${row.label} is over budget`, detail: `${formatUsd(row.actual)} of ${formatUsd(row.target)}.` });
  }
  const manual = new Set(bills.filter((b) => !b.bill.autoPay).map((b) => `/app/bills/${b.bill.id}`));
  for (const due of forecast?.events ?? []) {
    if (looks.length >= 5) break;
    if (due.to && manual.has(due.to) && !due.overdue && due.date - now < 7 * 86_400_000) {
      looks.push({ to: due.to, title: `${due.label} isn't on autopay`, detail: `${formatUsd(-due.amount)} is due ${dayName(due.date)}.` });
    }
  }

  return (
    <div className="space-y-5">
      <PageHeader
        title="Home"
        description={new Date(now).toLocaleDateString("en-US", { weekday: "long", month: "long", day: "numeric" })}
        refreshing={refreshing}
        onRefresh={() => void onRefresh()}
      />
      {loading ? <p className="text-muted text-sm">Loading home…</p> : null}
      {error ? <ErrorBanner message={error} /> : null}
      {started.state ? <GettingStartedCard state={started.state} hasBill={started.hasBill} save={started.save} /> : null}
      {!loading && !error && !hasData && !started.state ? (
        <EmptyState title="Nothing to show yet" description="Add a bill to see what's due." action={<AddFirstBill />} />
      ) : null}

      {!loading && !error && hasData ? (
        <div className="grid gap-5 lg:grid-cols-6 xl:grid-cols-12">
          <ForecastPanel forecast={forecast} cushion={cushion} className="lg:col-span-6 xl:col-span-8" />
          <NextPanel forecast={forecast} className="lg:col-span-3 xl:col-span-4" />

          <Panel title="Needs a look" className="lg:col-span-3 xl:col-span-4">
            {looks.length === 0 ? <p className="text-sm text-muted">Nothing right now.</p> : null}
            <ul className="divide-y divide-[var(--fl-chart-grid)] -my-1">
              {looks.slice(0, 5).map((l) => (
                <li key={l.title}>
                  <Link to={l.to} className="block py-2.5 group">
                    <span className={clsx("font-medium group-hover:underline", l.bad && "text-error")}>{l.title}</span>
                    <span className="block text-sm text-muted">{l.detail}</span>
                  </Link>
                </li>
              ))}
            </ul>
          </Panel>

          <Panel title="Net worth" right={<Open to="/app/accounts" />} className="lg:col-span-3 xl:col-span-4">
            <Figure value={formatUsd(accounts.netWorth.total)} note={change ? `${signed(change.amount)} in ${change.days} day${change.days === 1 ? "" : "s"}` : undefined} />
            {history ? (
              <NetWorthChart history={history} height={190} ticks={3} />
            ) : (
              <p className="text-sm text-muted">{formatUsd(accounts.netWorth.assets)} owned, {formatUsd(accounts.netWorth.debt)} owed.</p>
            )}
          </Panel>

          <SpendingPanel purchases={bank.hasAny ? purchases : null} now={now} className="lg:col-span-3 xl:col-span-4" />
          <MonthPanel className="lg:col-span-6 xl:col-span-8" />

          <Panel title="Closest goal" right={<Open to="/app/goals" />} className="lg:col-span-6 xl:col-span-4">
            {dash.primaryGoal ? (
              <div className="space-y-2">
                <div className="flex justify-between gap-3">
                  <span className="font-medium truncate">{dash.primaryGoal.name}</span>
                  <span className="text-sm text-muted">{Math.floor(goalProgressPercent(dash.primaryGoal))}%</span>
                </div>
                <Bar percent={goalProgressPercent(dash.primaryGoal)} />
                <p className="text-sm text-muted">{formatUsd(dash.primaryGoal.currentAmount)} of {formatUsd(dash.primaryGoal.targetAmount)}</p>
              </div>
            ) : (
              <p className="text-sm text-muted">{dash.goalCount ? "Every goal is complete." : "No goals yet."}</p>
            )}
          </Panel>
        </div>
      ) : null}
    </div>
  );
}

type Look = { to: string; title: string; detail: string; bad?: boolean };

const signed = (n: number) => `${n > 0 ? "+" : ""}${formatUsd(n)}`;

function Open({ to, children = "Open" }: { to: string; children?: ReactNode }) {
  return <Link to={to} className="text-sm text-accent hover:underline">{children}</Link>;
}

function Figure({ value, note }: { value: string; note?: string }) {
  return (
    <p className="flex flex-wrap items-baseline gap-x-3">
      <span className="text-3xl font-semibold tabular-nums">{value}</span>
      {note ? <span className="text-muted">{note}</span> : null}
    </p>
  );
}

function Bar({ percent, over }: { percent: number; over?: boolean }) {
  return (
    <div className="h-2 rounded-full bg-surfaceVariant overflow-hidden">
      <div className="h-full rounded-full" style={{ width: `${Math.min(100, Math.max(0, percent))}%`, background: over ? "var(--fl-error)" : "var(--fl-chart-1)" }} />
    </div>
  );
}

function ForecastPanel({ forecast, cushion, className }: { forecast: Forecast | null; cushion: number; className?: string }) {
  if (!forecast) {
    return (
      <Panel title="Checking over the next six weeks" className={className}>
        <p className="text-sm text-muted">
          Add a checking account with a balance in <Link to="/app/accounts" className="text-accent underline">Accounts</Link> to see where it's heading.
        </p>
      </Panel>
    );
  }
  const { days, events, low } = forecast;
  const at = (date: number) => days.findIndex((d) => d.date === date);
  const paydays = [...new Set(events.filter((e) => e.kind === "pay").map((e) => e.date))];
  const lowAt = at(low.date);
  return (
    <Panel
      title="Checking over the next six weeks"
      note="From your paydays, bills and card payments. Everyday spending isn't in it."
      right={<Cushion amount={cushion} />}
      className={className}
    >
      <Figure value={formatUsd(forecast.start)} note={lowAt > 0 ? `now, and ${formatUsd(low.balance)} at its lowest on ${dayName(low.date)}` : "now, its lowest point"} />
      <LineChart
        label={`Expected checking balance for six weeks, lowest ${formatUsd(low.balance)} on ${dayName(low.date)}`}
        height={270}
        fromZero
        names={days.map((d) => new Date(d.date).toLocaleDateString("en-US", { weekday: "short", month: "short", day: "numeric" }))}
        series={[{ name: "Checking", values: days.map((d) => d.balance), color: "var(--fl-chart-1)", step: true, fill: true }]}
        levels={cushion > 0 ? [{ value: cushion, label: `Your cushion, ${formatUsd(cushion)}` }] : []}
        ticks={days.flatMap((d, index) => (index % 7 === 0 ? [{ index, label: index === 0 ? "Today" : dayName(d.date) }] : []))}
        marks={[
          ...paydays.filter((d) => at(d) !== lowAt).map((d) => ({ index: at(d), label: "Payday" })),
          ...(lowAt > 0 ? [{ index: lowAt, label: "Lowest", color: "var(--fl-chart-5)", below: true }] : []),
        ]}
        detail={(i) => events.filter((e) => e.date === days[i]!.date).map((e) => `${e.label} ${signed(e.amount)}`)}
      />
    </Panel>
  );
}

/** The amount someone wants checking never to go under. It is saved with their settings. */
function Cushion({ amount }: { amount: number }) {
  const { settings, saveSettings, saving } = useAppSettingsData();
  const [open, setOpen] = useState(false);
  const [text, setText] = useState("");
  const save = async (e: FormEvent) => {
    e.preventDefault();
    const n = Math.max(0, Number(text.replace(/[$,\s]/g, "")) || 0);
    await saveSettings({ flags: { ...settings.flags, cushion: String(n) } }).then(() => setOpen(false), () => {});
  };
  if (!open) {
    return (
      <button type="button" className="text-sm text-accent hover:underline" onClick={() => { setText(amount ? String(amount) : ""); setOpen(true); }}>
        {amount ? "Change cushion" : "Set a cushion"}
      </button>
    );
  }
  return (
    <form onSubmit={(e) => void save(e)} className="flex items-center gap-2 text-sm">
      <label htmlFor="cushion" className="text-muted">Keep at least $</label>
      <input id="cushion" className="input w-24 py-1" inputMode="decimal" autoFocus value={text} onChange={(e) => setText(e.target.value)} />
      <button type="submit" className="btn-primary py-1 text-sm" disabled={saving}>Save</button>
      <button type="button" className="text-muted hover:underline" onClick={() => setOpen(false)}>Cancel</button>
    </form>
  );
}

function NextPanel({ forecast, className }: { forecast: Forecast | null; className?: string }) {
  const from = forecast?.days[0]?.date ?? 0;
  const next = forecast?.events.filter((e) => e.date - from <= 14.5 * 86_400_000) ?? [];
  const shown = next.slice(0, 9);
  return (
    <Panel title="Next 14 days" right={<Open to="/app/bills">All bills</Open>} className={className}>
      {next.length === 0 ? <p className="text-sm text-muted">Nothing due and no payday.</p> : null}
      <ul className="divide-y divide-[var(--fl-chart-grid)] -my-1">
        {shown.map((e, i) => (
          <li key={i} className="flex items-baseline gap-3 py-2">
            <span className={clsx("w-14 shrink-0 text-sm", e.overdue ? "text-error" : "text-muted")}>{e.overdue ? "Past due" : e.date === from ? "Today" : dayName(e.date)}</span>
            {e.to ? <Link to={e.to} className="flex-1 min-w-0 truncate font-medium hover:underline">{e.label}</Link> : <span className="flex-1 min-w-0 truncate font-medium">{e.label}</span>}
            <span className={clsx("font-mono tabular-nums text-sm", e.amount > 0 && "text-moneyColor font-semibold")}>{signed(e.amount)}</span>
          </li>
        ))}
      </ul>
      {next.length > shown.length ? <p className="text-sm text-muted">And {next.length - shown.length} more.</p> : null}
    </Panel>
  );
}

function SpendingPanel({ purchases, now, className }: { purchases: Txn[] | null; now: number; className?: string }) {
  const { summary } = useHouseholdBudget();
  const rows = [...summary.variableRows, ...summary.personalRows].filter((r) => r.key !== SAVINGS_CATEGORY_KEY && (r.target > 0 || r.actual > 0));
  const spent = rows.reduce((s, r) => s + r.actual, 0);
  const target = rows.reduce((s, r) => s + r.target, 0);
  const month = new Date(now).toLocaleDateString("en-US", { month: "long" });
  if (purchases) return <PacePanel purchases={purchases} now={now} title={`${month} spending`} className={className} />;
  return (
    <Panel title={`${month} spending`} right={<Open to="/app/spending" />} className={className}>
      {rows.length === 0 ? (
        <p className="text-sm text-muted">Set targets in Spending to follow them here.</p>
      ) : (
        <>
          <Figure value={formatUsd(spent)} note={target > 0 ? `of ${formatUsd(target)}` : undefined} />
          <ul className="space-y-2.5">
            {[...rows].sort((a, b) => b.target - a.target).slice(0, 5).map((r) => (
              <li key={r.key} className="space-y-1">
                <div className="flex justify-between gap-3 text-sm">
                  <span className="truncate">{r.label}</span>
                  <span className={clsx("font-mono tabular-nums whitespace-nowrap", r.target > 0 && r.actual > r.target && "text-error")}>{formatUsd(r.actual)}{r.target > 0 ? <span className="text-muted"> / {formatUsd(r.target)}</span> : null}</span>
                </div>
                <Bar percent={r.percentUsed} over={r.target > 0 && r.actual > r.target} />
              </li>
            ))}
          </ul>
        </>
      )}
    </Panel>
  );
}

/** This month's everyday spending beside last month's, day by day. */
function PacePanel({ purchases, now, title, className }: { purchases: Txn[]; now: number; title: string; className?: string }) {
  const d = new Date(now);
  const today = d.getDate();
  const month = (back: number) => periodDays(back ? "last" : "this", now).from.slice(0, 7);
  const length = (back: number) => new Date(d.getFullYear(), d.getMonth() + 1 - back, 0).getDate();
  const days = Math.max(length(0), length(1));
  const before = pace(purchases, month(1), length(1));
  const so = pace(purchases, month(0), length(0)).slice(0, today);
  const spent = so[so.length - 1] ?? 0;
  const gap = spent - before[Math.min(today, before.length) - 1]!;
  const named = (back: number) => new Date(d.getFullYear(), d.getMonth() - back, 1).toLocaleDateString("en-US", { month: "long" });
  const pad = (v: number[]) => Array.from({ length: days }, (_, i) => v[i] ?? null);
  const unsorted = purchases.filter((t) => t.category == null && t.date.startsWith(month(0))).length;
  return (
    <Panel title={title} right={<Open to="/app/spending" />} className={className}>
      <Figure value={formatUsd(spent)} note={Math.abs(gap) < 1 ? `level with ${named(1)}` : `${formatUsd(Math.abs(gap))} ${gap > 0 ? "more" : "less"} than ${named(1)} by now`} />
      <LineChart
        label={`Everyday spending added up by day: ${formatUsd(spent)} so far in ${named(0)}, ${formatUsd(before[before.length - 1]!)} in all of ${named(1)}`}
        height={190}
        fromZero
        names={Array.from({ length: days }, (_, i) => `Day ${i + 1}`)}
        series={[
          { name: named(0), values: pad(so), color: "var(--fl-chart-1)" },
          { name: named(1), values: pad(before), color: "var(--fl-chart-rest)" },
        ]}
        marks={[{ index: today - 1 }]}
        ticks={[1, 8, 15, 22, 29].filter((n) => n <= days).map((n) => ({ index: n - 1, label: String(n) }))}
      />
      <ul className="flex flex-wrap gap-x-5 text-sm">
        {[["var(--fl-chart-1)", named(0)], ["var(--fl-chart-rest)", named(1)]].map(([color, name]) => (
          <li key={name} className="flex items-center gap-2"><span className="h-0.5 w-4" style={{ background: color }} aria-hidden />{name}</li>
        ))}
      </ul>
      <p className="text-sm text-muted">Without bills and saving.{unsorted > 0 ? ` ${unsorted} not sorted yet ${unsorted === 1 ? "isn't" : "aren't"} counted.` : ""}</p>
    </Panel>
  );
}

function MonthPanel({ className }: { className?: string }) {
  const { summary, people, savedByMonthEnd } = useHouseholdBudget();
  const variable = [...summary.variableRows, ...summary.personalRows];
  const target = variable.find((r) => r.key === SAVINGS_CATEGORY_KEY)?.target ?? 0;
  const spending = variable.reduce((s, r) => s + r.target, 0) - target;
  // What pay sends to savings, investments and bitcoin is gone whether or not the budget plans for it.
  const savings = Math.max(target, savedByMonthEnd);
  const left = summary.takeHome - summary.totalBillActual - spending - savings;
  return (
    <Panel title="Where this month's pay goes" right={<span className="text-sm text-muted">{formatUsd(summary.takeHome)} take-home{people.length > 1 ? ", everyone together" : ""}</span>} className={className}>
      {summary.takeHome <= 0 ? (
        <p className="text-sm text-muted">Add your <Link to="/app/paycheck" className="text-accent underline">paycheck</Link> to see this.</p>
      ) : (
        <>
          <SplitBar
            parts={[
              { label: "Bills", value: summary.totalBillActual, color: "var(--fl-chart-1)" },
              { label: "Budgeted spending", value: spending, color: "var(--fl-chart-2)" },
              { label: "Saving", value: savings, color: "var(--fl-chart-3)" },
              { label: "Not assigned", value: left, color: "var(--fl-chart-rest)" },
            ]}
          />
          {left < 0 ? <p className="text-sm text-error">Bills, budgets and saving add up to {formatUsd(-left)} more than this month's pay.</p> : null}
        </>
      )}
    </Panel>
  );
}
