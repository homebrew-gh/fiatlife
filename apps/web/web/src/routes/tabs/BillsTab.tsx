import { useEffect, useMemo, useState } from "react";
import { Link, useLocation, useNavigate } from "react-router-dom";
import clsx from "clsx";
import { BillSheet, type BillSheetInput } from "../../components/BillSheet";
import { BillHouseholdBadges } from "../../components/bills/BillHousehold";
import { PastDueAutopayDialog } from "../../components/bills/PastDueAutopayDialog";
import { PayBillDialog } from "../../components/bills/PayBillDialog";
import { StatementsToReview } from "../../components/bills/StatementsToReview";
import { BarChart } from "../../components/charts/BarChart";
import { SplitBar } from "../../components/charts/SplitBar";
import { UpdateBalanceSheet } from "../../components/debt/UpdateBalanceSheet";
import { dayName } from "../../components/networth/NetWorthChart";
import { DataTable, EmptyState, ErrorBanner, PageHeader, Panel, SegmentedControl, StatList } from "../../components/ui";
import { useBankAccountsData } from "../../lib/bankAccountsData";
import {
  GENERAL_CATEGORY_LABELS,
  dueDatesInMonth,
  effectiveAmountDue,
  frequencyLabel,
  generalCategoryForBill,
  isPaidForCurrentCycle,
  upcomingDueDates,
  type Bill,
  type BillItem,
} from "../../lib/bill";
import { dueEntries, paidByMonth, stillToPay, yearChange, yearlyCost, type DueEntry, type DueState } from "../../lib/billCalendar";
import { useBillersData } from "../../lib/billersData";
import { costBasisBills, pastDueAutopayBills } from "../../lib/billsAggregation";
import { useBillsData } from "../../lib/billsData";
import { companyForBill } from "../../lib/companyHistory";
import { isRevolvingType, type CreditAccount } from "../../lib/creditAccount";
import { billDisplayAmount } from "../../lib/dashboard";
import { useDebtData } from "../../lib/debtData";
import { upcomingPaydays } from "../../lib/forecast";
import { formatUsd } from "../../lib/format";
import { useSalaryData } from "../../lib/salaryData";
import { useRecordBillPayment } from "../../lib/useBillPayment";
import { useNow } from "../../lib/useNow";
import { useSaveBill } from "../../lib/useSaveBill";
import { billId, useShown, useView } from "../../lib/view";

type Mode = "calendar" | "list";
const CATEGORY_COLORS = ["var(--fl-chart-1)", "var(--fl-chart-2)", "var(--fl-chart-3)", "var(--fl-chart-4)", "var(--fl-chart-5)", "var(--fl-chart-rest)"];

const firstOfMonth = (ms: number, move = 0) => {
  const d = new Date(ms);
  return new Date(d.getFullYear(), d.getMonth() + move, 1).getTime();
};
const monthName = (ms: number, now: number) =>
  new Date(ms).toLocaleDateString("en-US", { month: "long", ...(new Date(ms).getFullYear() === new Date(now).getFullYear() ? {} : { year: "numeric" }) });
const linkedAccount = (bill: Bill, accounts: CreditAccount[]) => accounts.find((a) => a.id === bill.linkedCreditAccountId || a.linkedBillId === bill.id);

export function BillsTab() {
  const navigate = useNavigate();
  const now = useNow();
  const data = useBillsData();
  const bills = useShown("bill", data.bills, billId);
  const { billers } = useBillersData();
  const { accounts: bankAccounts } = useBankAccountsData();
  const debt = useDebtData();
  const accounts = debt.accounts;
  const salary = useSalaryData();
  const { person, mine } = useView();
  const recordPayment = useRecordBillPayment();
  const saveBill = useSaveBill();

  const [mode, setMode] = useState<Mode>(() => (window.innerWidth < 1024 ? "list" : "calendar"));
  const [month, setMonth] = useState(() => firstOfMonth(now));
  const [search, setSearch] = useState("");
  const [picked, setPicked] = useState<string | null>(null);
  // "Add your first bill" on another screen comes here with the form open.
  const asked = (useLocation().state as { add?: boolean } | null)?.add === true;
  const [sheet, setSheet] = useState<BillItem | "new" | null>(asked ? "new" : null);
  useEffect(() => {
    if (asked) navigate(".", { replace: true, state: null });
  }, [asked, navigate]);
  const [paying, setPaying] = useState<BillItem | null>(null);
  const [balanceOf, setBalanceOf] = useState<CreditAccount | null>(null);
  const [autopay, setAutopay] = useState<"unseen" | "open" | "dismissed">("unseen");
  const [refreshing, setRefreshing] = useState(false);

  // A card or loan that is paid off has nothing due.
  const active = useMemo(() => costBasisBills(bills, accounts), [bills, accounts]);
  const matching = useMemo(() => {
    const words = search.trim().toLowerCase();
    if (!words) return active;
    return active.filter(({ bill }) => `${bill.name} ${bill.billerName ?? ""} ${GENERAL_CATEGORY_LABELS[generalCategoryForBill(bill)]}`.toLowerCase().includes(words));
  }, [active, search]);
  const thisMonth = useMemo(() => dueEntries(active, accounts, firstOfMonth(now), now), [active, accounts, now]);
  const entries = useMemo(() => dueEntries(matching, accounts, month, now), [matching, accounts, month, now]);
  const paydays = useMemo(() => {
    const pay = salary.config;
    if ((person != null && !mine) || !(pay.hourlyRate > 0 || (pay.annualSalary ?? 0) > 0)) return [];
    // Counted from the day before the month, since the first day is a payday too.
    return upcomingPaydays(pay, firstOfMonth(month, 1) - 1, month - 1);
  }, [salary.config, person, mine, month]);

  const late = useMemo(() => pastDueAutopayBills(active, now), [active, now]);
  useEffect(() => {
    if (late.length > 0) setAutopay((a) => (a === "unseen" ? "open" : a));
  }, [late.length]);

  // The one picked, or else the next one to pay.
  const selected = active.find((b) => b.bill.id === picked) ?? entries.find((e) => e.state === "late" || e.state === "due")?.item ?? matching[0];
  const pick = (item: BillItem) => {
    // On a narrow window the panel is far below: open the bill's page instead.
    if (window.innerWidth < 1024) navigate(`/app/bills/${item.bill.id}`);
    else setPicked(item.bill.id);
  };

  const onRefresh = async () => {
    setRefreshing(true);
    try {
      await Promise.all([data.reload(), debt.reload()]);
    } finally {
      setRefreshing(false);
    }
  };
  const onSave = async (input: BillSheetInput) => {
    const editing = sheet === "new" ? null : sheet;
    const id = await saveBill(input, editing);
    if (!editing) setPicked(id);
    setSheet(null);
  };

  return (
    <div className="space-y-5">
      <PageHeader
        title="Bills"
        description={active.length > 0 ? `${formatUsd(stillToPay(thisMonth))} still to pay in ${monthName(now, now)}.` : "What is due, and what it adds up to."}
        refreshing={refreshing}
        onRefresh={() => void onRefresh()}
        actions={<button type="button" className="btn-primary text-sm" onClick={() => setSheet("new")}>Add bill</button>}
      />
      {data.error ? <ErrorBanner message={data.error} /> : null}
      <StatementsToReview />
      {data.loading ? <p className="text-muted text-sm">Loading bills…</p> : null}
      {!data.loading && active.length === 0 ? (
        <EmptyState title="No bills yet" description="Add what you pay and when it's due." action={<button type="button" className="btn-primary" onClick={() => setSheet("new")}>Add your first bill</button>} />
      ) : null}

      {!data.loading && active.length > 0 ? (
        <>
          <div className="flex flex-wrap items-center gap-3">
            <input type="search" className="input max-w-xs" placeholder="Search bills" aria-label="Search bills" value={search} onChange={(e) => setSearch(e.target.value)} />
            <Link to="/app/bills/companies" className="text-sm text-accent hover:underline">Company history</Link>
          </div>
          {matching.length === 0 ? (
            <div className="flex flex-wrap items-center gap-3 text-sm">
              <p className="text-muted">No bill fits this search.</p>
              <button type="button" className="btn-ghost text-sm" onClick={() => setSearch("")}>Clear filters</button>
            </div>
          ) : null}
          <div className="grid gap-5 lg:grid-cols-12 items-start">
            <Panel
              title={monthName(month, now)}
              className="lg:col-span-8 xl:col-span-9"
              right={
                <div className="flex flex-wrap items-center gap-2">
                  <button type="button" className="btn-ghost text-sm py-1 px-3" aria-label="Month before" onClick={() => setMonth(firstOfMonth(month, -1))}>‹</button>
                  <button type="button" className="btn-ghost text-sm py-1 px-3" disabled={month === firstOfMonth(now)} onClick={() => setMonth(firstOfMonth(now))}>This month</button>
                  <button type="button" className="btn-ghost text-sm py-1 px-3" aria-label="Month after" onClick={() => setMonth(firstOfMonth(month, 1))}>›</button>
                  <SegmentedControl variant="pill" ariaLabel="Show bills as" value={mode} onChange={setMode} options={[{ id: "calendar", label: "Calendar" }, { id: "list", label: "List" }]} />
                </div>
              }
            >
              {mode === "calendar" ? (
                <Calendar month={month} now={now} entries={entries} paydays={paydays} selected={selected?.bill.id} onPick={pick} />
              ) : (
                <List entries={entries} now={now} selected={selected?.bill.id} saving={data.saving} onPick={pick} onPay={setPaying} />
              )}
            </Panel>

            {selected ? (
              <BillPanel
                item={selected}
                account={linkedAccount(selected.bill, accounts)}
                entry={thisMonth.find((e) => e.item.bill.id === selected.bill.id && (e.state === "late" || e.state === "due"))}
                payFrom={bankAccounts.find((a) => a.id === selected.bill.payFromBankAccountId)?.name ?? accounts.find((a) => a.id === selected.bill.payFromCreditAccountId)?.name}
                company={companyForBill(selected.bill, new Map(billers.map((b) => [b.id, b])))}
                amount={billDisplayAmount(selected.bill, accounts)}
                now={now}
                saving={data.saving}
                onPay={() => setPaying(selected)}
                onUnpay={() => void data.togglePaid(selected).catch(() => {})}
                onEdit={() => setSheet(selected)}
                onBalance={setBalanceOf}
                className="max-lg:hidden lg:col-span-4 xl:col-span-3"
              />
            ) : null}
          </div>
          <Costs items={matching} accounts={accounts} bankAccounts={bankAccounts} now={now} onPick={pick} />
        </>
      ) : null}

      <BillSheet open={sheet != null} editing={sheet === "new" ? null : sheet} billers={billers} bankAccounts={bankAccounts} creditAccounts={accounts} onClose={() => setSheet(null)} onSave={onSave} saving={data.saving} />
      <PayBillDialog
        item={paying}
        open={paying != null}
        onClose={() => setPaying(null)}
        onConfirm={async (amount, newBalance, date) => {
          if (paying) await recordPayment(paying, amount, newBalance, date);
        }}
        saving={data.saving}
      />
      <PastDueAutopayDialog
        bills={late}
        open={autopay === "open"}
        onClose={() => setAutopay("dismissed")}
        onConfirm={async (items) => {
          for (const item of items) await recordPayment(item, effectiveAmountDue(item.bill));
        }}
        onDismiss={() => setAutopay("dismissed")}
        saving={data.saving}
      />
      <UpdateBalanceSheet open={balanceOf != null} account={balanceOf} onClose={() => setBalanceOf(null)} onUpdate={debt.updateStatement} saving={debt.saving} />
    </div>
  );
}

const STATE_NAMES: Record<DueState, string> = { paid: "Paid", late: "Past due", due: "Due", past: "No payment saved" };
const DAYS = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];

function Calendar({ month, now, entries, paydays, selected, onPick }: { month: number; now: number; entries: DueEntry[]; paydays: number[]; selected?: string; onPick: (b: BillItem) => void }) {
  const first = new Date(month);
  const days = new Date(first.getFullYear(), first.getMonth() + 1, 0).getDate();
  const isToday = (day: number) => new Date(now).toDateString() === new Date(first.getFullYear(), first.getMonth(), day).toDateString();
  return (
    <>
      <div className="overflow-x-auto">
        <div className="grid grid-cols-7 gap-1 min-w-[680px]">
          {DAYS.map((d) => <div key={d} className="px-1.5 text-xs text-muted">{d}</div>)}
          {Array.from({ length: first.getDay() }, (_, i) => <div key={`before-${i}`} />)}
          {Array.from({ length: days }, (_, i) => i + 1).map((day) => {
            const due = entries.filter((e) => new Date(e.date).getDate() === day);
            return (
              <div key={day} className={clsx("min-h-[5.5rem] min-w-0 rounded-lg border p-1.5 flex flex-col gap-1", isToday(day) ? "border-2 border-primary" : "border-[var(--fl-chart-grid)]")}>
                <span className={clsx("text-xs", isToday(day) ? "font-bold" : "text-muted")}>{day}{isToday(day) ? " Today" : ""}</span>
                {due.map((e) => (
                  <button
                    key={`${e.item.bill.id}-${e.date}`}
                    type="button"
                    title={`${e.item.bill.name}, ${formatUsd(e.amount)}, ${STATE_NAMES[e.state].toLowerCase()}`}
                    onClick={() => onPick(e.item)}
                    className={clsx(
                      "flex w-full justify-between gap-1 rounded px-1.5 py-0.5 text-xs text-left",
                      e.state === "late" ? "badge-error" : e.state === "due" ? "bg-primaryContainer text-onPrimaryContainer" : "bg-surfaceVariant text-muted",
                      e.item.bill.id === selected && "ring-2 ring-primary",
                    )}
                  >
                    <span className="truncate">{e.item.bill.name}</span>
                    <span className="tabular-nums">{Math.round(e.amount).toLocaleString("en-US")}</span>
                  </button>
                ))}
                {paydays.some((d) => new Date(d).getDate() === day) ? <span className="rounded border px-1.5 py-0.5 text-xs" style={{ borderColor: "var(--fl-chart-2)" }}>Payday</span> : null}
              </div>
            );
          })}
        </div>
      </div>
      <p className="text-xs text-muted">Gray is done, green is coming up, red is past due. Outlined is a payday.</p>
    </>
  );
}

function List({ entries, now, selected, saving, onPick, onPay }: { entries: DueEntry[]; now: number; selected?: string; saving: boolean; onPick: (b: BillItem) => void; onPay: (b: BillItem) => void }) {
  if (entries.length === 0) return <p className="text-sm text-muted">Nothing due this month.</p>;
  const today = new Date(now).setHours(0, 0, 0, 0);
  // What is still to pay comes first.
  const open = (e: DueEntry) => e.state === "late" || e.state === "due";
  const rows = [...entries.filter(open), ...entries.filter((e) => !open(e))];
  // Only the next date of a bill can be marked paid.
  const next = new Set<string>();
  return (
    <DataTable label="Bills this month" columns={[{ label: "Due" }, { label: "Bill" }, { label: "Category", wide: true }, { label: "Amount", num: true }, { label: "", num: true }]}>
      {rows.map((e) => {
        const { bill } = e.item;
        const payable = open(e) && !next.has(bill.id);
        if (payable) next.add(bill.id);
        const days = Math.round((e.date - today) / 86_400_000);
        return (
          <tr key={`${bill.id}-${e.date}`} className={bill.id === selected ? "bg-surfaceVariant" : undefined}>
            <td className="whitespace-nowrap">
              {dayName(e.date)}
              {open(e) ? <span className={clsx("block text-xs", e.state === "late" ? "text-error" : "text-muted")}>{e.state === "late" ? "Past due" : days === 0 ? "Today" : days === 1 ? "Tomorrow" : `In ${days} days`}</span> : null}
            </td>
            <td>
              <button type="button" className="font-medium text-left hover:underline" onClick={() => onPick(e.item)}>{bill.name}</button>
              <span className="flex flex-wrap gap-1.5 text-xs text-muted">{bill.autoPay ? "Autopay" : null}<BillHouseholdBadges bill={bill} /></span>
            </td>
            <td className="text-muted max-sm:hidden">{GENERAL_CATEGORY_LABELS[generalCategoryForBill(bill)]}</td>
            <td className="num">{formatUsd(e.amount)}</td>
            <td className="text-right">
              {payable ? <button type="button" className="btn-paid" disabled={saving} aria-label={`Mark ${bill.name} paid`} onClick={() => onPay(e.item)}>Paid</button> : open(e) ? null : <span className="text-xs text-muted">{STATE_NAMES[e.state]}</span>}
            </td>
          </tr>
        );
      })}
    </DataTable>
  );
}

function BillPanel({ item, account, entry, payFrom, company, amount, now, saving, onPay, onUnpay, onEdit, onBalance, className }: {
  item: BillItem;
  account?: CreditAccount;
  /** The date still to pay this month. */
  entry?: DueEntry;
  payFrom?: string;
  company: { key: string; name: string } | null;
  amount: number;
  now: number;
  saving: boolean;
  onPay: () => void;
  onUnpay: () => void;
  onEdit: () => void;
  onBalance: (a: CreditAccount) => void;
  className?: string;
}) {
  const { bill } = item;
  const months = paidByMonth(bill, 12, now);
  const total = months.reduce((s, m) => s + m.amount, 0);
  const change = yearChange(bill);
  const highest = Math.max(...months.map((m) => m.amount));
  const paid = !entry && isPaidForCurrentCycle(bill, now);
  const next = entry?.date ?? upcomingDueDates(bill, now + 400 * 86_400_000, now)[0];
  return (
    <Panel title={bill.name} note={`${GENERAL_CATEGORY_LABELS[generalCategoryForBill(bill)]}, ${frequencyLabel(bill.frequency).toLowerCase()}`} right={<Link to={`/app/bills/${bill.id}`} className="text-sm text-accent hover:underline">Open bill</Link>} className={className}>
      <p className="text-3xl font-semibold tabular-nums">{formatUsd(amount)}</p>
      <BillHouseholdBadges bill={bill} />
      <div className="flex flex-wrap gap-2">
        {paid ? <button type="button" className="btn-ghost text-sm" disabled={saving} onClick={onUnpay}>Mark unpaid</button> : <button type="button" className="btn-primary text-sm" disabled={saving} onClick={onPay}>Mark paid</button>}
        <button type="button" className="btn-ghost text-sm" onClick={onEdit}>Edit</button>
        {account ? <button type="button" className="btn-ghost text-sm" onClick={() => onBalance(account)}>Update balance</button> : null}
      </div>
      {total > 0 ? (
        <BarChart
          label={`What ${bill.name} cost in each of the last 12 months`}
          bars={months.map((m, i) => ({
            value: m.amount,
            name: new Date(m.month).toLocaleDateString("en-US", { month: "long", year: "numeric" }),
            tick: new Date(m.month).toLocaleDateString("en-US", { month: "narrow" }),
            color: i === 11 ? "var(--fl-chart-1)" : "color-mix(in srgb, var(--fl-chart-1) 45%, var(--fl-surface))",
            label: m.amount > 0 && i === months.findIndex((x) => x.amount === highest) ? formatUsd(m.amount).replace(/\.\d\d$/, "") : undefined,
          }))}
        />
      ) : null}
      <StatList
        rows={[
          { label: paid ? "Next due" : "Due", value: next == null ? "No date" : entry?.state === "late" ? <span className="text-error">{dayName(next)}, past due</span> : dayName(next) },
          { label: "Paid from", value: `${payFrom ?? "Not set"}${bill.autoPay ? ", autopay" : ""}` },
          ...(total > 0 ? [{ label: "Last 12 months", value: formatUsd(total) }] : []),
          ...(change ? [{ label: "A year earlier", value: formatUsd(change.before) }] : []),
          ...(bill.statementEntries?.length ? [{ label: "Statements", value: `${bill.statementEntries.length} saved` }] : []),
        ]}
      />
      {company ? <Link to={`/app/bills/companies/${encodeURIComponent(company.key)}`} className="text-sm text-accent hover:underline">All of {company.name}</Link> : null}
    </Panel>
  );
}

function Costs({ items, accounts, bankAccounts, now, onPick }: { items: BillItem[]; accounts: CreditAccount[]; bankAccounts: { id: string; name: string }[]; now: number; onPick: (b: BillItem) => void }) {
  const rows = useMemo(
    () =>
      items
        // What was bought on a card is counted where it was spent.
        .filter(({ bill }) => {
          const account = linkedAccount(bill, accounts);
          return account ? !isRevolvingType(account.type) : bill.creditCardDetails == null;
        })
        .map((item) => ({ item, category: generalCategoryForBill(item.bill), yearly: yearlyCost(item.bill, accounts, now), note: worthKnowing(item.bill, now) }))
        .filter((r) => r.yearly > 0)
        .sort((a, b) => b.yearly - a.yearly),
    [items, accounts, now],
  );
  const total = rows.reduce((s, r) => s + r.yearly, 0);
  if (total <= 0) return null;
  const notes = rows.some((r) => r.note);
  const sum = (key: (r: (typeof rows)[number]) => string) => {
    const by = new Map<string, number>();
    for (const r of rows) by.set(key(r), (by.get(key(r)) ?? 0) + r.yearly / 12);
    return [...by].sort((a, b) => b[1] - a[1]);
  };
  const categories = sum((r) => GENERAL_CATEGORY_LABELS[r.category]);
  const shown = categories.length > 6 ? [...categories.slice(0, 5), ["Everything else", categories.slice(5).reduce((s, c) => s + c[1], 0)] as [string, number]] : categories;
  const from = sum(({ item: { bill } }) => bankAccounts.find((a) => a.id === bill.payFromBankAccountId)?.name ?? accounts.find((a) => a.id === bill.payFromCreditAccountId)?.name ?? "Not set");
  return (
    <div className="grid gap-5 lg:grid-cols-12 items-start">
      <Panel title="What each bill costs in a year" note="Card payments are left out: what was bought on the card is spending." right={<span className="font-mono tabular-nums font-medium">{formatUsd(total)}</span>} className="lg:col-span-8 xl:col-span-9">
        <DataTable label="Bills by yearly cost" columns={[{ label: "Bill" }, { label: "Category", wide: true }, { label: "Due", wide: true }, { label: "A month", num: true }, { label: "A year", num: true }, { label: "Share", num: true, wide: true }, ...(notes ? [{ label: "Worth knowing", wide: true }] : [])]}>
          {rows.map(({ item, category, yearly, note }) => (
            <tr key={item.bill.id}>
              <td><button type="button" className="font-medium text-left hover:underline" onClick={() => onPick(item)}>{item.bill.name}</button></td>
              <td className="text-muted max-sm:hidden">{GENERAL_CATEGORY_LABELS[category]}</td>
              <td className="text-muted max-sm:hidden">{whenDue(item.bill, now)}</td>
              <td className="num">{formatUsd(yearly / 12)}</td>
              <td className="num">{formatUsd(yearly)}</td>
              <td className="num max-sm:hidden">{Math.round((yearly / total) * 100)}%</td>
              {notes ? <td className="text-sm text-muted max-sm:hidden">{note}</td> : null}
            </tr>
          ))}
        </DataTable>
      </Panel>
      <div className="lg:col-span-4 xl:col-span-3 space-y-5">
        <Panel title="A month by category">
          <SplitBar list parts={shown.map(([label, value], i) => ({ label, value, color: CATEGORY_COLORS[i]! }))} />
        </Panel>
        <Panel title="A month by account">
          <StatList rows={from.map(([label, value]) => ({ label, value: formatUsd(value) }))} />
        </Panel>
      </div>
    </div>
  );
}

function whenDue(bill: Bill, now: number): string {
  if (bill.frequency === "MONTHLY" && !bill.recurrenceUnit) {
    const n = bill.dueDay ?? 1;
    const end = n % 100 >= 11 && n % 100 <= 13 ? "th" : (["th", "st", "nd", "rd"][n % 10] ?? "th");
    return `${n}${end}`;
  }
  const year = new Date(now).getFullYear();
  for (let m = new Date(now).getMonth(), i = 0; i < 13; i++) {
    const date = dueDatesInMonth(bill, new Date(year, m + i, 15).getTime()).find((d) => d >= now - 86_400_000);
    if (date != null) return dayName(date);
  }
  return "";
}

function worthKnowing(bill: Bill, now: number): string {
  if (bill.coverage === "partial" && bill.coveredAmount) return `${formatUsd(bill.coveredAmount)} is paid by ${bill.coveredBy || "someone else"}`;
  if (bill.rateValidUntilMillis != null && bill.rateValidUntilMillis > now) return `Price holds until ${dayName(bill.rateValidUntilMillis, true)}`;
  const change = yearChange(bill);
  const by = change ? change.now - change.before : 0;
  return Math.abs(by) >= 0.5 ? `${by > 0 ? "Up" : "Down"} ${formatUsd(Math.abs(by))} from a year earlier` : "";
}
