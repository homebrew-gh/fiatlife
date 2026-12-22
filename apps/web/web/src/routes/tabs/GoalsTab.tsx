import { useMemo, useState } from "react";
import { useWidth } from "../../components/charts/LineChart";
import { SplitBar } from "../../components/charts/SplitBar";
import { GoalSheet } from "../../components/goals/GoalSheet";
import { UpdateProgressSheet } from "../../components/goals/UpdateProgressSheet";
import { EmptyState, ErrorBanner, PageHeader, Panel, Slider, StatList } from "../../components/ui";
import { OWN_SERVER } from "../../lib/api";
import { SAVINGS_CATEGORY_KEY } from "../../lib/budget";
import { formatPayoffDate } from "../../lib/debtPayoff";
import { formatUsd } from "../../lib/format";
import {
  GOAL_CATEGORY_LABELS,
  goalIsComplete,
  goalMonthlyNeeded,
  goalMonthsRemaining,
  goalMonthsToDate,
  goalProgressPercent,
  goalRemainingAmount,
  summarizeGoals,
  type FinancialGoal,
} from "../../lib/goal";
import { useGoalsData } from "../../lib/goalsData";
import { useHouseholdBudget } from "../../lib/householdBudget";
import { useNow } from "../../lib/useNow";
import { recordId, useShown, useView } from "../../lib/view";

/** Each goal's own color, or the chart's colors in turn when two goals share one. */
function goalColors(goals: FinancialGoal[]): Map<string, string> {
  const own = goals.every((g) => /^#[0-9A-Fa-f]{6}$/.test(g.color)) && new Set(goals.map((g) => g.color.toLowerCase())).size === goals.length;
  return new Map(goals.map((g, i) => [g.id, own ? g.color : i < 5 ? `var(--fl-chart-${i + 1})` : "var(--fl-chart-rest)"]));
}
const inMonths = (n: number, now: number) => {
  const d = new Date(now);
  return formatPayoffDate(new Date(d.getFullYear(), d.getMonth() + n, 1).getTime());
};

export function GoalsTab() {
  const data = useGoalsData();
  const goals = useShown("goal", data.goals, recordId);
  const { person } = useView();
  const now = useNow();
  const { summary } = useHouseholdBudget();
  const [editing, setEditing] = useState<FinancialGoal | "new" | null>(null);
  const [updating, setUpdating] = useState<FinancialGoal | null>(null);
  const [deletingId, setDeletingId] = useState<string | null>(null);
  const [refreshing, setRefreshing] = useState(false);
  // Monthly amounts being tried out, by goal, until they are saved.
  const [tried, setTried] = useState<Record<string, number>>({});

  // Each goal as it would be with the amount being tried.
  const open = useMemo(
    () => goals.filter((g) => !goalIsComplete(g)).map((g) => ({ ...g, monthlyContribution: tried[g.id] ?? g.monthlyContribution })),
    [goals, tried],
  );
  const done = goals.filter(goalIsComplete);
  const colors = useMemo(() => goalColors(goals), [goals]);
  const colorOf = (g: FinancialGoal) => colors.get(g.id)!;
  const changed = goals.filter((g) => tried[g.id] != null && tried[g.id] !== g.monthlyContribution);
  const totals = summarizeGoals(goals);
  const monthly = open.reduce((s, g) => s + g.monthlyContribution, 0);

  const budgeted = [...summary.variableRows, ...summary.personalRows].reduce((s, r) => s + (r.key === SAVINGS_CATEGORY_KEY ? 0 : r.target), 0);
  const costs = summary.totalBillActual + budgeted;
  const left = summary.takeHome - costs - monthly;
  const needed = open.flatMap((g) => {
    const n = goalMonthlyNeeded(g, now);
    return n == null ? [] : [[g.id, n] as const];
  });
  const fund = goals.find((g) => g.category === "EMERGENCY_FUND");

  const onRefresh = async () => {
    setRefreshing(true);
    try {
      await data.reload();
    } finally {
      setRefreshing(false);
    }
  };
  const onSaveAmounts = async () => {
    for (const g of changed) {
      await data.saveGoal({ ...g, monthlyContribution: tried[g.id]! });
      setTried(({ [g.id]: _, ...rest }) => rest);
    }
  };
  const onDelete = async (goal: FinancialGoal) => {
    if (!window.confirm(`Delete "${goal.name}"?${OWN_SERVER ? "" : " This syncs to your relay."}`)) return;
    setDeletingId(goal.id);
    try {
      await data.deleteGoal(goal);
    } finally {
      setDeletingId(null);
    }
  };

  return (
    <div className="space-y-5">
      <PageHeader
        title="Goals"
        description={goals.length > 0 ? `${formatUsd(totals.totalSaved)} saved of ${formatUsd(totals.totalTarget)}.` : "What you're saving for."}
        refreshing={refreshing}
        onRefresh={() => void onRefresh()}
        refreshDisabled={data.loading}
        actions={<button type="button" className="btn-primary text-sm" onClick={() => setEditing("new")} disabled={data.saving}>Add goal</button>}
      />
      {data.error ? <ErrorBanner message={data.error} /> : null}
      {data.loading ? <p className="text-sm text-muted">Loading goals…</p> : null}
      {!data.loading && goals.length === 0 ? (
        <EmptyState title="No goals yet" description="Add one to see when you'll reach it." action={<button type="button" className="btn-primary" onClick={() => setEditing("new")}>Add your first goal</button>} />
      ) : null}

      {!data.loading && goals.length > 0 ? (
        <div className="grid gap-5 lg:grid-cols-12">
          {open.length > 0 ? (
            <>
              <Panel title="When each goal is reached" right={open.some((g) => g.targetDate != null) ? <span className="text-sm text-muted">The upright mark is the date you want</span> : null} className="lg:col-span-7 xl:col-span-8">
                <Timeline goals={open} colorOf={colorOf} now={now} />
              </Panel>
              <Panel title="Monthly saving" className="lg:col-span-5 xl:col-span-4">
                <p className="flex flex-wrap items-baseline gap-x-3">
                  <span className="text-3xl font-semibold tabular-nums">{formatUsd(monthly)}</span>
                  <span className="text-muted">a month to goals</span>
                </p>
                {person == null && summary.takeHome > 0 ? (
                  <p className={left < 0 ? "text-sm text-error" : "text-sm text-muted"}>
                    {left < 0 ? `That is ${formatUsd(-left)} more than this month's pay leaves after bills and budgets.` : `${formatUsd(left)} of this month's pay is still free after bills, budgets and goals.`}
                  </p>
                ) : null}
                <div className="flex flex-wrap gap-2 mt-auto">
                  {changed.length > 0 ? (
                    <>
                      <button type="button" className="btn-primary text-sm" disabled={data.saving} onClick={() => void onSaveAmounts().catch(() => {})}>Save amounts</button>
                      <button type="button" className="btn-ghost text-sm" onClick={() => setTried({})}>Undo</button>
                    </>
                  ) : null}
                  {needed.some(([id, n]) => open.find((g) => g.id === id)!.monthlyContribution < n) ? (
                    <button
                      type="button"
                      className="btn-ghost text-sm"
                      onClick={() => setTried((t) => ({ ...t, ...Object.fromEntries(needed.map(([id, n]) => [id, Math.max(n, open.find((g) => g.id === id)!.monthlyContribution)])) }))}
                    >
                      Meet every date
                    </button>
                  ) : null}
                </div>
              </Panel>
            </>
          ) : null}

          {[...open, ...done].map((g) => {
            const need = goalMonthlyNeeded(g, now);
            const months = goalMonthsRemaining(g);
            const complete = goalIsComplete(g);
            const wanted = goalMonthsToDate(g, now);
            const late = !complete && wanted != null && (months == null || months > wanted);
            const id = `goal-${g.id}`;
            return (
              <Panel key={g.id} title={g.name} note={GOAL_CATEGORY_LABELS[g.category]} right={complete ? <span className="text-sm font-medium text-moneyColor">Complete</span> : null} className="lg:col-span-6 xl:col-span-4">
                <p className="flex flex-wrap items-baseline gap-x-2">
                  <span className="text-2xl font-semibold tabular-nums">{formatUsd(g.currentAmount)}</span>
                  <span className="text-muted">of {formatUsd(g.targetAmount)}, {Math.floor(goalProgressPercent(g))}%</span>
                </p>
                <div className="h-2 rounded-full bg-surfaceVariant overflow-hidden">
                  <div className="h-full rounded-full" style={{ width: `${goalProgressPercent(g)}%`, background: colorOf(g) }} />
                </div>
                {!complete ? (
                  <>
                    <Slider
                      id={id}
                      label="Each month"
                      text={formatUsd(g.monthlyContribution)}
                      value={g.monthlyContribution}
                      // Far enough to make the date, or to finish within a year.
                      max={Math.max(500, Math.ceil(Math.max(need ?? 0, data.goals.find((x) => x.id === g.id)?.monthlyContribution ?? 0, goalRemainingAmount(g) / 12) / 100) * 100)}
                      step={5}
                      onChange={(n) => setTried((t) => ({ ...t, [g.id]: n }))}
                    />
                    <StatList
                      rows={[
                        { label: "Reached", value: months == null ? "Not at this rate" : inMonths(months, now) },
                        ...(g.targetDate != null ? [{ label: "Wanted by", value: formatPayoffDate(g.targetDate) }] : []),
                      ]}
                    />
                    {g.targetDate != null ? (
                      <p className={late ? "text-sm text-error" : "text-sm text-moneyColor"}>{!late ? "On time" : need == null ? "The date has passed" : `Late. ${formatUsd(need)} a month makes the date.`}</p>
                    ) : null}
                  </>
                ) : null}
                {g.notes ? <p className="text-sm text-muted whitespace-pre-wrap">{g.notes}</p> : null}
                <div className="flex flex-wrap gap-2 mt-auto pt-1">
                  <button type="button" className="btn-ghost text-sm" onClick={() => setUpdating(data.goals.find((x) => x.id === g.id) ?? null)}>Update saved</button>
                  <button type="button" className="btn-ghost text-sm" onClick={() => setEditing(data.goals.find((x) => x.id === g.id) ?? null)}>Edit</button>
                  <button type="button" className="btn-ghost text-sm text-error ml-auto" disabled={deletingId === g.id} onClick={() => void onDelete(g)}>{deletingId === g.id ? "Deleting…" : "Delete"}</button>
                </div>
              </Panel>
            );
          })}

          <Panel title="What your savings are for" right={<span className="font-mono tabular-nums font-medium">{formatUsd(totals.totalSaved)}</span>} className={fund && costs > 0 ? "lg:col-span-7 xl:col-span-8" : "lg:col-span-12"}>
            {totals.totalSaved > 0 ? <SplitBar parts={goals.map((g) => ({ label: g.name, value: g.currentAmount, color: colorOf(g) }))} /> : <p className="text-sm text-muted">Nothing saved yet.</p>}
          </Panel>
          {fund && costs > 0 ? (
            <Panel title={`${fund.name} covers`} className="lg:col-span-5 xl:col-span-4">
              <p className="flex flex-wrap items-baseline gap-x-3">
                <span className="text-3xl font-semibold tabular-nums">{(fund.currentAmount / costs).toFixed(1)} months</span>
                <span className="text-muted">of bills and budgeted spending</span>
              </p>
              <p className="text-sm text-muted">At {formatUsd(fund.targetAmount)} it covers {(fund.targetAmount / costs).toFixed(1)}.</p>
            </Panel>
          ) : null}
        </div>
      ) : null}

      <GoalSheet
        open={editing != null}
        goal={editing === "new" ? null : editing}
        onClose={() => setEditing(null)}
        onSave={async (input) => {
          if (editing && editing !== "new") {
            await data.saveGoal({ ...editing, ...input });
            const { id } = editing;
            setTried(({ [id]: _, ...rest }) => rest);
          } else await data.addGoal(input);
          setEditing(null);
        }}
        saving={data.saving}
      />
      <UpdateProgressSheet open={updating != null} goal={updating} onClose={() => setUpdating(null)} onUpdate={data.updateProgress} saving={data.saving} />
    </div>
  );
}

/** A bar to the month each goal is reached, with a mark at the date wanted. */
function Timeline({ goals, colorOf, now }: { goals: FinancialGoal[]; colorOf: (g: FinancialGoal) => string; now: number }) {
  const [ref, width] = useWidth<HTMLDivElement>();
  const rows = goals.map((g) => ({ goal: g, months: goalMonthsRemaining(g), wanted: goalMonthsToDate(g, now) }));
  // Whole years, up to ten: later than that runs off the edge and says so.
  const furthest = Math.max(12, ...rows.flatMap((r) => [r.months ?? 0, r.wanted ?? 0]));
  const span = Math.min(120, Math.ceil(furthest / 12) * 12);
  const names = width < 520 ? 0 : 150;
  const row = names ? 46 : 58;
  const height = rows.length * row + 30;
  const x = (m: number) => names + 6 + ((Math.max(width, 200) - names - 20) * Math.min(m, span)) / span;
  // Dates need some 75 pixels each.
  const every = [6, 12, 24, 60, 120].find((m) => span % m === 0 && x(m) - x(0) >= 75) ?? span;
  return (
    <div ref={ref} className="w-full" style={{ height }}>
      {width > 0 ? (
        <svg role="img" aria-label={`When each goal is reached: ${rows.map((r) => `${r.goal.name} ${r.months == null ? "not at this rate" : inMonths(r.months, now)}`).join(", ")}`} width={width} height={height} className="block text-xs">
          {Array.from({ length: span / every + 1 }, (_, i) => i * every).map((m) => (
            <g key={m}>
              <line x1={x(m)} x2={x(m)} y1={0} y2={height - 24} stroke="var(--fl-chart-grid)" />
              <text x={x(m)} y={height - 6} textAnchor={m === 0 ? "start" : m === span ? "end" : "middle"} fill="var(--fl-on-surface-variant)">{m === 0 ? "Now" : inMonths(m, now)}</text>
            </g>
          ))}
          {rows.map(({ goal, months, wanted }, i) => {
            const y = i * row + (names ? 14 : 24);
            const end = x(months ?? 0);
            const text = months == null ? "Nothing going in" : inMonths(months, now);
            const inside = end > width - 80;
            const short = goal.name.length > 20 ? `${goal.name.slice(0, 19)}…` : goal.name;
            return (
              <g key={goal.id}>
                <text x={names ? 0 : x(0)} y={names ? y + 13 : y - 6} fill="var(--fl-on-surface)" fontWeight={500} fontSize={13}>{short}</text>
                {months != null ? <rect x={x(0)} y={y} width={Math.max(4, end - x(0))} height={18} rx={4} fill={colorOf(goal)} /> : null}
                {wanted != null ? <line x1={x(wanted)} x2={x(wanted)} y1={y - 5} y2={y + 23} stroke="var(--fl-surface)" strokeWidth={6} /> : null}
                {wanted != null ? <line x1={x(wanted)} x2={x(wanted)} y1={y - 5} y2={y + 23} stroke="var(--fl-on-surface)" strokeWidth={2} /> : null}
                {/* Its date sits past the bar, unless the mark or the edge is there. */}
                <text x={inside ? width - 14 : Math.max(end, wanted != null && x(wanted) - end < 105 && x(wanted) >= end ? x(wanted) : end) + 8} y={inside ? y - 5 : y + 13} textAnchor={inside ? "end" : "start"} fill="var(--fl-on-surface)">{text}</text>
              </g>
            );
          })}
        </svg>
      ) : null}
    </div>
  );
}
