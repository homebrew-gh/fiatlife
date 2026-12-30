import { useMemo, useState } from "react";
import { Link } from "react-router-dom";
import clsx from "clsx";
import { LineChart } from "../components/charts/LineChart";
import { spread } from "../components/networth/NetWorthChart";
import { DataTable, EmptyState, ErrorBanner, PageHeader, Panel, SegmentedControl, Slider, StatList } from "../components/ui";
import { useAppSettingsData } from "../lib/appSettingsData";
import { CREDIT_ACCOUNT_TYPE_LABELS, effectiveApr, effectiveMonthlyPayment } from "../lib/creditAccount";
import { useDebtData } from "../lib/debtData";
import { formatMonths, formatPayoffDate } from "../lib/debtPayoff";
import { STRATEGY_DESCRIPTIONS, buildDebtPlan, parseSavedPlan, promoExpiryWarnings, type SavedDebtPlan } from "../lib/debtPlanner";
import { formatUsd } from "../lib/format";
import { recordId, useShown } from "../lib/view";

export function DebtPlannerRoute() {
  const debt = useDebtData();
  const { settings, saveSettings, saving } = useAppSettingsData();
  const shown = useShown("credit_account", debt.accounts, recordId);
  const saved = useMemo(() => parseSavedPlan(settings.flags.debtPlan), [settings.flags.debtPlan]);
  // What is being tried out, until it is saved.
  const [tried, setTried] = useState<SavedDebtPlan | null>(null);
  const plan = tried ?? saved;
  const set = (part: Partial<SavedDebtPlan>) => setTried({ ...plan, ...part });
  const changed = tried != null && JSON.stringify(tried) !== JSON.stringify(saved);

  const owing = useMemo(() => shown.filter((a) => a.currentBalance > 0.005), [shown]);
  const hasMortgage = owing.some((a) => a.type === "MORTGAGE");
  const others = owing.filter((a) => a.type !== "MORTGAGE");
  // With nothing else to pay off, the mortgage is the plan.
  const withMortgage = plan.mortgage || others.length === 0;
  const accounts = useMemo(() => (withMortgage ? owing : owing.filter((a) => a.type !== "MORTGAGE")), [owing, withMortgage]);

  const { strategy, extra, perAccount } = plan;
  const result = useMemo(() => buildDebtPlan(accounts, strategy, extra, perAccount), [accounts, strategy, extra, perAccount]);
  const plain = useMemo(() => buildDebtPlan(accounts, strategy, 0), [accounts, strategy]);
  const promos = useMemo(() => promoExpiryWarnings(accounts, result), [accounts, result]);
  const adds = extra > 0 || accounts.some((a) => (perAccount[a.id] ?? 0) > 0);
  const sooner = plain.months - result.months;

  const onSave = () =>
    void saveSettings({ flags: { ...settings.flags, debtPlan: JSON.stringify(plan) } }).then(() => setTried(null), () => {});

  return (
    <div className="space-y-5">
      <PageHeader
        title="Debt plan"
        description={hasMortgage && !withMortgage ? "Everything except the mortgage." : "What paying a little more each month does."}
        actions={
          <>
            {changed ? <button type="button" className="btn-ghost text-sm" onClick={() => setTried(null)}>Undo</button> : null}
            <button type="button" className="btn-primary text-sm" disabled={!changed || saving} onClick={onSave}>Save this plan</button>
          </>
        }
      />
      {debt.loading ? <p className="text-sm text-muted">Loading accounts…</p> : null}
      {debt.error ? <ErrorBanner message={debt.error} /> : null}
      {!debt.loading && owing.length === 0 ? (
        <EmptyState title="Nothing owed" description="Add a card or loan to plan paying it off." action={<Link to="/app/accounts" state={{ add: "debt" }} className="btn-primary">Add a card or loan</Link>} />
      ) : null}

      {owing.length > 0 ? (
        <div className="grid gap-5 lg:grid-cols-12">
          <Panel title="Balance over time" className="lg:col-span-7 xl:col-span-8">
            {result.feasible ? <PlanChart plan={result.timeline} plain={adds && plain.feasible ? plain.timeline : null} /> : <p className="text-error">These payments never pay the debt off. Add more each month.</p>}
          </Panel>

          <Panel title="Try a plan" className="lg:col-span-5 xl:col-span-4">
            <Slider id="extra" label="Extra each month" text={formatUsd(extra)} value={extra} max={Math.max(2000, extra)} step={25} onChange={(n) => set({ extra: n })} />
            <div className="space-y-1.5">
              <SegmentedControl ariaLabel="Which debt first" value={strategy} onChange={(s) => set({ strategy: s })} options={[{ id: "AVALANCHE", label: "Highest rate first" }, { id: "SNOWBALL", label: "Smallest first" }]} />
              <p className="text-sm text-muted">{STRATEGY_DESCRIPTIONS[strategy].replace(/^.*— (.)/, (_, c: string) => c.toUpperCase())}</p>
            </div>
            {hasMortgage && others.length > 0 ? (
              <label className="flex items-center gap-2 text-sm">
                <input type="checkbox" className="accent-accent h-4 w-4" checked={plan.mortgage} onChange={(e) => set({ mortgage: e.target.checked })} />
                Include the mortgage
              </label>
            ) : null}
            <StatList
              rows={[
                { label: "Debt free", value: result.debtFreeDateMs != null ? formatPayoffDate(result.debtFreeDateMs) : "Never" },
                ...(adds && result.feasible && plain.feasible
                  ? [
                      { label: "Sooner by", value: sooner > 0 ? formatMonths(sooner) : "The same month" },
                      { label: "Interest saved", value: formatUsd(Math.max(0, plain.totalInterest - result.totalInterest)) },
                    ]
                  : []),
                ...(result.feasible ? [{ label: "Interest left to pay", value: formatUsd(result.totalInterest) }] : []),
                { label: "Paid each month", value: formatUsd(result.monthlyBudget) },
              ]}
            />
          </Panel>

          <Panel title="Order of payoff" note="When one is paid off, its payment goes to the next." className="lg:col-span-12">
            <DataTable
              label="Order of payoff"
              columns={[
                { label: "Debt" },
                { label: "Balance", num: true },
                { label: "Rate", num: true, wide: true },
                { label: "Payment", num: true, wide: true },
                { label: "Always add", num: true },
                { label: "Interest", num: true, wide: true },
                { label: "Paid off", num: true },
                ...(adds ? [{ label: "With nothing extra", num: true, wide: true }] : []),
              ]}
            >
              {result.accounts.map((r) => {
                const a = accounts.find((x) => x.id === r.accountId)!;
                const promo = promos.find((p) => p.accountId === a.id);
                const was = plain.accounts.find((x) => x.accountId === a.id);
                return (
                  <tr key={a.id}>
                    <td>
                      <Link to={`/app/debt/${a.id}`} className="font-medium hover:underline">{a.name}</Link>
                      <span className="block text-xs text-muted">{CREDIT_ACCOUNT_TYPE_LABELS[a.type]}</span>
                      {promo ? (
                        <span className="block text-xs text-error">
                          Not paid off when the promotional rate ends in {promo.monthsUntilExpiry} month{promo.monthsUntilExpiry === 1 ? "" : "s"}{promo.deferredInterest ? ", so deferred interest may be charged" : ""}
                        </span>
                      ) : null}
                    </td>
                    <td className="num">{formatUsd(a.currentBalance)}</td>
                    <td className="num max-sm:hidden">{(effectiveApr(a) * 100).toFixed(1)}%</td>
                    <td className="num max-sm:hidden">{formatUsd(effectiveMonthlyPayment(a))}</td>
                    <td className="num">
                      <input
                        type="number"
                        min={0}
                        step={25}
                        aria-label={`Always add to ${a.name}, dollars a month`}
                        className="input w-20 py-1 text-right"
                        placeholder="0"
                        value={perAccount[a.id] || ""}
                        onChange={(e) => set({ perAccount: { ...perAccount, [a.id]: Math.max(0, Number(e.target.value) || 0) } })}
                      />
                    </td>
                    <td className="num max-sm:hidden">{formatUsd(r.totalInterest)}</td>
                    <td className={clsx("num", r.payoffDateMs == null && "text-error")}>{r.payoffDateMs != null ? formatPayoffDate(r.payoffDateMs) : "Never"}</td>
                    {adds ? <td className="num max-sm:hidden text-muted">{was?.payoffDateMs != null ? formatPayoffDate(was.payoffDateMs) : "Never"}</td> : null}
                  </tr>
                );
              })}
            </DataTable>
          </Panel>
        </div>
      ) : null}
    </div>
  );
}

/** The balance month by month, against the same payments with nothing extra. */
function PlanChart({ plan, plain }: { plan: number[]; plain: number[] | null }) {
  const count = Math.max(plan.length, plain?.length ?? 0);
  const start = new Date();
  const month = (i: number) => new Date(start.getFullYear(), start.getMonth() + i, 1).toLocaleDateString("en-US", { month: "short", year: "numeric" });
  const fill = (line: number[]) => Array.from({ length: count }, (_, i) => line[i] ?? null);
  const series = [
    ...(plain ? [{ name: "Nothing extra", values: fill(plain), color: "var(--fl-chart-rest)" }] : []),
    { name: "This plan", values: fill(plan), color: "var(--fl-chart-1)" },
  ];
  return (
    <>
      {plain ? (
        <ul className="flex flex-wrap gap-x-6 gap-y-1 text-sm text-muted">
          {[...series].reverse().map((s) => (
            <li key={s.name} className="flex items-center gap-2"><span aria-hidden className="h-0.5 w-4" style={{ background: s.color }} />{s.name}</li>
          ))}
        </ul>
      ) : null}
      <LineChart
        label={`What is left to pay each month until ${month(plan.length - 1)}`}
        height={320}
        fromZero
        names={Array.from({ length: count }, (_, i) => month(i))}
        series={series}
        ticks={spread(count, 5).map((index) => ({ index, label: index === 0 ? "Now" : month(index) }))}
        marks={[...(plain ? [{ index: plain.length - 1, series: 0 }] : []), { index: plan.length - 1, series: series.length - 1 }]}
      />
    </>
  );
}
