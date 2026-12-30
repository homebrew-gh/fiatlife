import { useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { Link, useSearchParams } from "react-router-dom";
import clsx from "clsx";
import { BarChart } from "../../components/charts/BarChart";
import { SortingPanels } from "../../components/spending/SortingPanel";
import { TransactionPanel } from "../../components/spending/TransactionPanel";
import { DataTable, ErrorBanner, PageHeader, Panel, SegmentedControl } from "../../components/ui";
import { useBillsData } from "../../lib/billsData";
import { useBudgetData } from "../../lib/budgetData";
import { SAVINGS_CATEGORY_KEY, VARIABLE_CATEGORIES } from "../../lib/budget";
import { isConnected } from "../../lib/cypherlog";
import { formatUsd } from "../../lib/format";
import { useHouseholdBudget } from "../../lib/householdBudget";
import { useSimpleFinData } from "../../lib/simplefinData";
import { useSpendingData } from "../../lib/spendingData";
import { categoryNames, getTransaction, HIDDEN, INCOME, needsLook, periodDays, toCsv, totals, TRANSFER, useTransactions, type Period, type SpendingMonth, type Txn } from "../../lib/transactions";
import { useNow } from "../../lib/useNow";
import { usePeople, useView } from "../../lib/view";
import { BudgetTab } from "./BudgetTab";

const PAGE = 50;

/** Transactions where the bank sends them, else the budget by hand. */
export function SpendingTab() {
  const { hasAny, months } = useSpendingData();
  const { status } = useSimpleFinData();
  const [budget, setBudget] = useState(false);
  if (!months) return <p className="text-sm text-muted">Loading spending…</p>;
  if (!hasAny) {
    return (
      <div className="mx-auto max-w-5xl">
        <BudgetTab
          hint={
            <div className="notice-panel flex flex-wrap items-center justify-between gap-3 p-4 text-sm">
              <p className="flex-1 min-w-[14rem]">
                No purchases yet. {status?.connected ? "Your bank is connected, but no account here is linked to it, or it hasn't sent any." : "They come in from your bank through SimpleFIN."}
              </p>
              <Link to="/app/settings" className="btn-ghost text-sm">{status?.connected ? "Link your accounts" : "Connect a bank"}</Link>
            </div>
          }
        />
      </div>
    );
  }
  const change = (
    <SegmentedControl ariaLabel="What to show" options={[{ id: "list", label: "Transactions" }, { id: "budget", label: "Budget" }]} value={budget ? "budget" : "list"} onChange={(v) => setBudget(v === "budget")} />
  );
  if (budget) {
    return (
      <div className="mx-auto max-w-5xl">
        <BudgetTab header={<PageHeader title="Budget" description="One budget for the household, whoever's figures are chosen." actions={change} />} />
      </div>
    );
  }
  return <Spending months={months!} change={change} onBudget={() => setBudget(true)} />;
}

function Spending({ months, change, onBudget }: { months: SpendingMonth[]; change: ReactNode; onBudget: () => void }) {
  const now = useNow();
  const { person } = useView();
  const people = usePeople();
  const { version, changed } = useSpendingData();
  const { sync, busy: syncing, status } = useSimpleFinData();
  const [period, setPeriod] = useState<Period>("this");
  const { from, to } = periodDays(period, now);
  const { list, error } = useTransactions(from, to, person, version);
  const names = useMemo(() => categoryNames(people), [people]);
  const { bills } = useBillsData();
  const billNames = useMemo(() => new Map(bills.map((b) => [b.bill.id, b.bill.name])), [bills]);

  const [look, setLook] = useState(false);
  const [category, setCategory] = useState("");
  const [account, setAccount] = useState("");
  const [text, setText] = useState("");
  const [rows, setRows] = useState(PAGE);
  // CypherLog's pages open a payment by its address, whatever period it is in.
  const [params, setParams] = useSearchParams();
  const wanted = params.get("txn");
  const [open, setOpen] = useState<string | null>(wanted);
  const [apart, setApart] = useState<Txn | "none" | null>(null);
  const [cypherlog, setCypherlog] = useState(false);
  const detail = useRef<HTMLDivElement>(null);
  useEffect(() => setRows(PAGE), [look, category, account, text, period, person]);

  const all = useMemo(() => list ?? [], [list]);
  const accounts = useMemo(() => [...new Map(all.map((t) => [t.accountId, t.accountName]))].sort((a, b) => a[1].localeCompare(b[1])), [all]);
  const used = useMemo(() => [...totals(all).keys()].sort((a, b) => (names.get(a) ?? a).localeCompare(names.get(b) ?? b)), [all, names]);
  const waiting = all.filter(needsLook).length;
  const shown = useMemo(() => {
    const words = text.trim().toLowerCase();
    return all.filter(
      (t) =>
        (!look || needsLook(t)) &&
        (!category || t.category === category || t.splits?.some((p) => p.category === category)) &&
        (!account || t.accountId === account) &&
        (!words || `${t.name} ${t.description} ${t.merchant} ${Math.abs(t.amount).toFixed(2)}`.toLowerCase().includes(words)),
    );
  }, [all, look, category, account, text]);
  const chosen = all.find((t) => t.id === open) ?? (apart && apart !== "none" && apart.id === open ? apart : null);

  useEffect(() => {
    let live = true;
    isConnected().then((c) => live && setCypherlog(c), () => {});
    return () => {
      live = false;
    };
  }, []);
  useEffect(() => {
    if (!wanted) return;
    let live = true;
    setOpen(wanted);
    getTransaction(wanted).then(
      (t) => {
        if (!live) return;
        setApart(t ?? "none");
        if (t) requestAnimationFrame(() => detail.current?.scrollIntoView({ block: "nearest" }));
      },
      () => {},
    );
    return () => {
      live = false;
    };
  }, [wanted, version]);
  const show = (id: string | null) => {
    setOpen(id);
    if (wanted && id !== wanted) {
      setApart(null);
      setParams((p) => { p.delete("txn"); return p; }, { replace: true });
    }
  };

  const pick = (t: Txn) => {
    show(t.id);
    // Beside the list there's room for both; otherwise go to it.
    if (window.innerWidth < 1024) requestAnimationFrame(() => detail.current?.scrollIntoView({ behavior: "smooth", block: "start" }));
  };
  const saved = (next: boolean) => {
    if (next) {
      const at = shown.findIndex((t) => t.id === open);
      const after = [...shown.slice(at + 1), ...shown.slice(0, Math.max(0, at))].find((t) => needsLook(t) && t.merchant !== chosen?.merchant);
      show(after?.id ?? null);
    }
    changed();
  };

  const download = () => {
    const url = URL.createObjectURL(new Blob([toCsv(shown, names)], { type: "text/csv" }));
    const a = Object.assign(document.createElement("a"), { href: url, download: `spending-${from}-to-${to}.csv` });
    a.click();
    URL.revokeObjectURL(url);
  };

  const month = (back: number) => {
    const d = new Date(now);
    return new Date(d.getFullYear(), d.getMonth() - back, 1).toLocaleDateString("en-US", { month: "short" });
  };
  const sum = shown.reduce((s, t) => s + t.amount, 0);

  return (
    <div className="space-y-5">
      <PageHeader
        title="Spending"
        description={status?.connected ? "From your banks, through SimpleFIN." : "From your banks. SimpleFIN is no longer connected."}
        refreshing={syncing}
        onRefresh={() => void (status?.connected ? sync().catch(() => {}) : Promise.resolve()).finally(changed)}
        actions={
          <>
            {change}
            <SegmentedControl ariaLabel="Period" options={[{ id: "last", label: month(1) }, { id: "this", label: month(0) }, { id: "quarter", label: "3 months" }, { id: "year", label: "Year" }]} value={period} onChange={setPeriod} />
            <button type="button" className="btn-ghost text-sm" disabled={shown.length === 0} onClick={download}>Export CSV</button>
          </>
        }
      />
      {error ? <ErrorBanner message={error} /> : null}
      {wanted && apart === "none" ? <p className="notice-panel p-3 text-sm">That payment isn&apos;t here. It may have been removed, or be in an account that isn&apos;t shared with you.</p> : null}

      <div className="grid gap-5 lg:grid-cols-3 lg:grid-rows-[auto_1fr] items-start">
        <Panel title="Transactions" className="lg:col-span-2 lg:row-span-2" right={<input type="search" className="input w-52 py-1.5" aria-label="Search transactions" placeholder="Search" value={text} onChange={(e) => setText(e.target.value)} />}>
          <div className="flex flex-wrap items-center gap-2">
            <button type="button" aria-pressed={!look} className={look ? "filter-chip" : "filter-chip-active"} onClick={() => setLook(false)}>All</button>
            <button type="button" aria-pressed={look} className={look ? "filter-chip-active" : "filter-chip"} onClick={() => setLook(true)}>Needs a look ({waiting})</button>
            <select aria-label="Category" className="input w-auto py-1.5 text-sm" value={category} onChange={(e) => setCategory(e.target.value)}>
              <option value="">Any category</option>
              {used.map((k) => <option key={k} value={k}>{names.get(k) ?? k}</option>)}
            </select>
            <select aria-label="Account" className="input w-auto py-1.5 text-sm" value={account} onChange={(e) => setAccount(e.target.value)}>
              <option value="">Any account</option>
              {accounts.map(([id, name]) => <option key={id} value={id}>{name}</option>)}
            </select>
          </div>
          {list == null && !error ? <p className="text-sm text-muted">Loading…</p> : null}
          {list != null && shown.length === 0 ? (
            text || category || account ? (
              <div className="flex flex-wrap items-center gap-3 text-sm">
                <p className="text-muted">No transaction fits these filters.</p>
                <button type="button" className="btn-ghost text-sm" onClick={() => { setText(""); setCategory(""); setAccount(""); setLook(false); }}>Clear filters</button>
              </div>
            ) : <p className="text-sm text-muted">{look ? "Everything is sorted." : "No transactions in this period."}</p>
          ) : null}
          {shown.length ? (
            <>
              <DataTable label="Transactions" columns={[{ label: "Date" }, { label: "Name" }, { label: "Category", wide: true }, { label: "Account", wide: true }, { label: "Amount", num: true }]}>
                {shown.slice(0, rows).map((t) => <Line key={t.id} t={t} names={names} bill={t.billId ? billNames.get(t.billId) : undefined} open={t.id === open} onOpen={() => pick(t)} />)}
              </DataTable>
              <div className="flex flex-wrap justify-between gap-3 text-sm text-muted">
                <span>{Math.min(rows, shown.length)} of {shown.length}, {formatUsd(sum)} in all</span>
                {shown.length > rows ? <button type="button" className="text-accent hover:underline" onClick={() => setRows(rows + PAGE * 2)}>Show more</button> : null}
              </div>
            </>
          ) : null}
        </Panel>

        <div ref={detail} className={clsx("min-w-0 scroll-mt-20", chosen && "max-lg:order-first", !chosen && waiting === 0 && "hidden")}>
          {chosen ? (
            <TransactionPanel txn={chosen} cypherlog={cypherlog} alike={all.filter((t) => t.merchant === chosen.merchant)} onSaved={saved} onClose={() => show(null)} />
          ) : waiting > 0 ? (
            <Panel title={`${waiting} to look at`}>
              <p className="text-sm text-muted">They have no category yet, look like a bill's payment, or came to more or less than the bill.</p>
              <button type="button" className="btn-primary text-sm self-start" onClick={() => pick(all.find(needsLook)!)}>Start with the newest</button>
            </Panel>
          ) : null}
        </div>
        <BudgetPanel onEdit={onBudget} />
      </div>

      <Months months={months} names={names} />
      <div className="grid gap-5 lg:grid-cols-2">
        <SortingPanels fresh={version} onChanged={changed} />
      </div>
    </div>
  );
}

function Line({ t, names, bill, open, onOpen }: { t: Txn; /** The bill it paid. */ bill?: string; names: Map<string, string>; open: boolean; onOpen: () => void }) {
  const aside = t.category === TRANSFER || t.category === INCOME || t.category === HIDDEN;
  const sorted = t.suggestedBill ? (
    <span className="tag-look">{t.suggestedBill.name}?</span>
  ) : t.oldPrice != null ? (
    <span className="tag-look">{bill ?? "Bill"}: new price?</span>
  ) : t.category == null ? (
    <span className="tag-look">Pick a category</span>
  ) : (
    <span className={aside ? "text-muted" : undefined}>
      {names.get(t.category) ?? t.category}
      {bill ? <span className="block text-xs text-muted">{bill}{t.billAuto ? ", paid automatically" : ""}</span> : null}
    </span>
  );
  return (
    <tr className={clsx("cursor-pointer hover:bg-surfaceVariant", open && "bg-surfaceVariant")} onClick={onOpen}>
      <td className="whitespace-nowrap text-muted">{new Date(`${t.date}T00:00`).toLocaleDateString("en-US", { month: "short", day: "numeric" })}</td>
      <td className="max-w-[16rem]">
        <button type="button" className="block w-full truncate text-left font-medium" aria-expanded={open}>{t.name}</button>
        {t.pending ? <span className="block text-xs text-muted">Pending</span> : null}
        <span className="block text-sm sm:hidden">{sorted}</span>
      </td>
      <td className="max-sm:hidden">{sorted}</td>
      <td className="max-sm:hidden text-muted">{t.accountName}</td>
      <td className={clsx("num", t.amount > 0 && "text-moneyColor", t.pending && "opacity-70")}>{t.amount > 0 ? "+" : ""}{formatUsd(t.amount)}</td>
    </tr>
  );
}

function BudgetPanel({ onEdit }: { onEdit: () => void }) {
  const { summary } = useHouseholdBudget();
  const { loading } = useBudgetData();
  const rows = [...summary.variableRows, ...summary.personalRows].filter((r) => r.key !== SAVINGS_CATEGORY_KEY && (r.target > 0 || r.actual > 0));
  const target = rows.reduce((s, r) => s + r.target, 0);
  const left = target - rows.reduce((s, r) => s + r.actual, 0);
  if (loading) return null;
  return (
    <Panel title={`${new Date().toLocaleDateString("en-US", { month: "long" })} budget`} right={<button type="button" className="text-sm text-accent hover:underline" onClick={onEdit}>{target > 0 ? "Edit targets" : "Set targets"}</button>}>
      {target > 0 ? (
        <p className="flex flex-wrap items-baseline gap-x-3">
          <span className={clsx("text-3xl font-semibold tabular-nums", left < 0 && "text-error")}>{formatUsd(Math.abs(left))}</span>
          <span className="text-muted">{left < 0 ? "over" : "left this month"}</span>
        </p>
      ) : null}
      <ul className="space-y-3">
        {rows.map((r) => {
          const over = r.target > 0 && r.actual > r.target;
          return (
            <li key={r.key} className="space-y-1">
              <div className="flex justify-between gap-3 text-sm">
                <span className="truncate font-medium">{r.label}</span>
                <span className="font-mono tabular-nums whitespace-nowrap">{formatUsd(r.actual)}{r.target > 0 ? <span className="text-muted"> / {formatUsd(r.target)}</span> : null}</span>
              </div>
              {r.target > 0 ? (
                <div className="h-2 rounded-full bg-surfaceVariant overflow-hidden">
                  <div className="h-full rounded-full" style={{ width: `${Math.min(100, Math.max(0, r.percentUsed))}%`, background: over ? "var(--fl-error)" : "var(--fl-chart-1)" }} />
                </div>
              ) : null}
              {r.manual > 0 && r.bank > 0 ? <p className="text-xs text-muted">{formatUsd(r.manual)} of it was typed in by hand.</p> : null}
              {over ? <p className="text-xs text-error">Over by {formatUsd(r.actual - r.target)}</p> : null}
            </li>
          );
        })}
      </ul>
      {rows.length === 0 ? <p className="text-sm text-muted">Nothing sorted this month yet.</p> : null}
    </Panel>
  );
}

/** Each everyday category over six months, all on one scale. */
function Months({ months, names }: { months: SpendingMonth[]; names: Map<string, string> }) {
  const spent = (key: string) => months.map((m) => Math.max(0, m.categories.get(key) ?? 0));
  const keys = [...new Set(months.flatMap((m) => [...m.categories.keys()]))]
    .filter((k) => k !== SAVINGS_CATEGORY_KEY && (VARIABLE_CATEGORIES.some((v) => v.key === k) || k.startsWith("PERSONAL_SPENDING:")))
    .map((key) => ({ key, bars: spent(key), sum: spent(key).reduce((a, b) => a + b, 0) }))
    .filter((k) => k.sum > 0)
    .sort((a, b) => b.sum - a.sum)
    .slice(0, 8);
  if (keys.length === 0) return null;
  const max = Math.max(...keys.flatMap((k) => k.bars));
  const at = (m: string, o: Intl.DateTimeFormatOptions) => new Date(`${m}-01T00:00`).toLocaleDateString("en-US", o);
  return (
    <Panel title="Six months by category" note="The household together, all on one scale. This month isn't over yet.">
      <div className="grid gap-x-8 gap-y-5 sm:grid-cols-2 lg:grid-cols-4">
        {keys.map((k) => (
          <div key={k.key}>
            <h3 className="font-medium text-sm">{names.get(k.key) ?? k.key}</h3>
            <BarChart
              label={`${names.get(k.key) ?? k.key} by month: ${k.bars.map((v, i) => `${at(months[i]!.month, { month: "short" })} ${formatUsd(v)}`).join(", ")}`}
              height={130}
              max={max}
              bars={k.bars.map((value, i) => ({
                value,
                name: at(months[i]!.month, { month: "long", year: "numeric" }),
                tick: at(months[i]!.month, { month: "short" }),
                color: i === k.bars.length - 1 ? "var(--fl-chart-1)" : "color-mix(in srgb, var(--fl-chart-1) 45%, var(--fl-surface))",
                label: i === k.bars.length - 1 ? `$${Math.round(value).toLocaleString("en-US")}` : undefined,
              }))}
            />
          </div>
        ))}
      </div>
    </Panel>
  );
}
