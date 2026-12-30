import { useEffect, useMemo, useState } from "react";
import { Link, useLocation, useNavigate } from "react-router-dom";
import clsx from "clsx";
import { BitcoinWalletSheet } from "../components/bitcoin/BitcoinWalletSheet";
import { NomoxcelWallets } from "../components/bitcoin/NomoxcelWallets";
import { SplitBar } from "../components/charts/SplitBar";
import { CreditAccountSheet } from "../components/debt/CreditAccountSheet";
import { MortgageGoalsPrompt } from "../components/debt/MortgageGoalsPrompt";
import { UpdateBalanceSheet } from "../components/debt/UpdateBalanceSheet";
import { NetWorthChart } from "../components/networth/NetWorthChart";
import { PhysicalCashSheet } from "../components/networth/PhysicalCashSheet";
import { BankAccountEditor } from "../components/settings/BankAccountEditor";
import { DataTable, EmptyState, ErrorBanner, PageHeader, Panel, SegmentedControl } from "../components/ui";
import { BANK_ACCOUNT_TYPE_LABELS, bankAccountType, isCashAccount, type BankAccount } from "../lib/bankAccount";
import { isPastDue } from "../lib/bill";
import { useBillsData } from "../lib/billsData";
import { satsToUsd, walletDetail, type BitcoinWallet } from "../lib/bitcoin";
import { follow } from "../lib/nomoxcel";
import { useBitcoinData } from "../lib/bitcoinData";
import { findLinkedBill } from "../lib/creditBillLink";
import {
  CREDIT_ACCOUNT_TYPE_LABELS,
  dueUrgency,
  effectiveApr,
  effectiveMonthlyPayment,
  isPromotionActive,
  monthsUntilPromotionEnds,
  utilizationPercent,
  type CreditAccount,
} from "../lib/creditAccount";
import { isMinimumPaymentTrap, monthlyInterest } from "../lib/debtPayoff";
import { useDebtData } from "../lib/debtData";
import { formatUsd } from "../lib/format";
import { useGoalsData } from "../lib/goalsData";
import { changeOver, useNetWorthHistory } from "../lib/netWorthHistory";
import type { PhysicalCash } from "../lib/physicalCash";
import { usePhysicalCashData } from "../lib/physicalCashData";
import { formatBalanceAsOf } from "../lib/simplefin";
import { useSimpleFinData } from "../lib/simplefinData";
import { useAccounts } from "../lib/useAccounts";
import { useView } from "../lib/view";

type Range = "90" | "365" | "1830";
/** What is open over the page. A record without an id is a new one. */
type Editing =
  | { kind: "bank"; account: BankAccount }
  | { kind: "cash"; holding: PhysicalCash | null }
  | { kind: "wallet"; wallet: BitcoinWallet | null }
  | { kind: "debt" }
  | { kind: "statement"; account: CreditAccount }
  | { kind: "goals"; account: CreditAccount };

type Owned = { id: string; name: string; type: string; detail?: string; value: number | null; open: () => void };

export function AccountsRoute() {
  const navigate = useNavigate();
  const { person } = useView();
  const accounts = useAccounts();
  const { bankAccounts, wallets, holdings, debts, usdPerBtc, netWorth } = accounts;
  const btc = useBitcoinData();
  const cash = usePhysicalCashData();
  const debt = useDebtData();
  const { bills } = useBillsData();
  const goals = useGoalsData();
  const banks = useSimpleFinData();
  const [range, setRange] = useState<Range>("365");
  // The debt plan's button comes here with the form for a card or loan open.
  const asked = (useLocation().state as { add?: string } | null)?.add === "debt";
  const [editing, setEditing] = useState<Editing | null>(asked ? { kind: "debt" } : null);
  useEffect(() => {
    if (asked) navigate(".", { replace: true, state: null });
  }, [asked, navigate]);
  const [refreshing, setRefreshing] = useState(false);
  const close = () => setEditing(null);

  const history = useNetWorthHistory(Number(range), person, netWorth.total);
  const change = history && changeOver(history.days.map((d) => d.total));
  const changeOf = (id: string) => (history ? changeOver(history.accounts.get(id) ?? []) : null);

  const owned = useMemo<Owned[]>(() => {
    const rows: Owned[] = [
      ...bankAccounts.map((a) => ({
        id: a.id,
        name: a.name,
        type: BANK_ACCOUNT_TYPE_LABELS[bankAccountType(a)],
        detail: a.simplefinAccountKey && a.balanceAsOf ? `Synced ${formatBalanceAsOf(a.balanceAsOf)}` : undefined,
        value: a.balance ?? null,
        open: () => setEditing({ kind: "bank", account: a }),
      })),
      ...holdings.map((h) => ({ id: h.id, name: h.name, type: "Physical cash", value: h.amount, open: () => setEditing({ kind: "cash", holding: h }) })),
      ...wallets.map((w) => ({
        id: w.id,
        name: w.name,
        type: "Bitcoin",
        detail: walletDetail(w),
        value: usdPerBtc != null ? satsToUsd(w.sats, usdPerBtc) : null,
        open: () => setEditing({ kind: "wallet", wallet: w }),
      })),
      ...debts
        .filter((a) => a.type === "MORTGAGE" && (a.homePrice ?? 0) > 0)
        .map((a) => ({ id: `home:${a.id}`, name: "Home", type: "Purchase price", detail: a.name, value: a.homePrice!, open: () => navigate(`/app/debt/${a.id}`) })),
    ];
    return rows.sort((a, b) => (b.value ?? -1) - (a.value ?? -1));
  }, [bankAccounts, holdings, wallets, debts, usdPerBtc, navigate]);

  const owed = useMemo(() => [...debts].sort((a, b) => b.currentBalance - a.currentBalance), [debts]);
  const invested = bankAccounts.filter((a) => !isCashAccount(a) && a.balance != null);

  const none = !accounts.loading && !accounts.error && owned.length === 0 && owed.length === 0;

  const onRefresh = async () => {
    setRefreshing(true);
    try {
      // A sync brings the new balances into the accounts itself.
      if (banks.status?.connected) await banks.sync();
      await accounts.reload();
    } finally {
      setRefreshing(false);
    }
  };

  return (
    <div className="space-y-5">
      <PageHeader title="Accounts" description="Everything you own and owe." refreshing={refreshing || banks.busy} onRefresh={() => void onRefresh()} actions={<AddMenu onPick={setEditing} />} />
      {accounts.loading ? <p className="text-muted text-sm">Loading accounts…</p> : null}
      {accounts.error ? <ErrorBanner message={accounts.error} /> : null}
      {banks.error ? <ErrorBanner message={banks.error} /> : null}

      {none ? (
        <>
          <EmptyState title="No accounts yet" description="Add what you own and what you owe." action={<AddMenu label="Add an account" className="inline-block" onPick={setEditing} />} />
          <NomoxcelWallets wallets={btc.wallets} onChanged={btc.reload} />
        </>
      ) : null}
      {none ? null : <div className="grid gap-5 lg:grid-cols-12">
        <Panel
          title="Net worth"
          className="lg:col-span-8"
          right={
            history && history.days.length > 1 ? (
              <SegmentedControl variant="pill" ariaLabel="How far back" value={range} onChange={setRange} options={[{ id: "90", label: "3 months" }, { id: "365", label: "1 year" }, { id: "1830", label: "All" }]} />
            ) : null
          }
        >
          <p className="flex flex-wrap items-baseline gap-x-3">
            <span className="text-3xl font-semibold tabular-nums">{formatUsd(netWorth.total)}</span>
            {change ? <span className="text-muted">{plus(change.amount)} in {change.days} day{change.days === 1 ? "" : "s"}</span> : null}
          </p>
          {netWorth.bitcoinUsd == null ? <p className="text-sm text-error">There's no bitcoin price right now, so bitcoin isn't counted.</p> : null}
          {history ? <NetWorthChart history={history} height={280} ticks={6} /> : null}
        </Panel>

        <Panel title="What it's made of" className="lg:col-span-4">
          <SplitBar
            list
            parts={[
              { label: "Home equity", value: netWorth.homeEquity, color: "var(--fl-chart-1)" },
              { label: invested.length === 1 ? invested[0]!.name : "Investments", value: netWorth.invested, color: "var(--fl-chart-2)" },
              { label: "Bitcoin", value: netWorth.bitcoinUsd ?? 0, color: "var(--fl-chart-3)" },
              { label: "Cash", value: netWorth.cash, color: "var(--fl-chart-4)" },
            ]}
          />
          <dl className="text-sm border-t border-outline pt-2">
            {netWorth.homeEquity < 0 ? <Line label="Home, less than is owed" value={formatUsd(netWorth.homeEquity)} /> : null}
            <Line label={netWorth.homeValue > 0 ? "Other debt" : "Debt"} value={formatUsd(-netWorth.otherDebt)} />
          </dl>
          {netWorth.missingHomePrice ? <p className="text-sm text-muted">Your mortgage has no home price, so it counts only as debt. Add the price on the loan's page to count what you've paid off.</p> : null}
        </Panel>

        <Panel title="What you own" className="lg:col-span-12 xl:col-span-6" right={<Total value={netWorth.assets} />}>
          {owned.length === 0 && !accounts.loading ? <p className="text-sm text-muted">Nothing yet. Add a bank account, cash or bitcoin.</p> : null}
          {owned.length > 0 ? (
            <DataTable label="What you own" columns={[{ label: "Account" }, { label: "Type", wide: true }, { label: "Balance", num: true }, ...(history ? [{ label: "30 days", num: true }] : [])]}>
              {owned.map((o) => (
                <tr key={o.id}>
                  <td>
                    <button type="button" className="font-medium text-left hover:underline" onClick={o.open}>{o.name}</button>
                    {o.detail ? <span className="block text-xs text-muted">{o.detail}</span> : null}
                  </td>
                  <td className="text-muted max-sm:hidden">{o.type}</td>
                  <td className="num">{o.value == null ? "—" : formatUsd(o.value)}</td>
                  {history ? <Change of={changeOf(o.id)?.amount} /> : null}
                </tr>
              ))}
            </DataTable>
          ) : null}
          <NomoxcelWallets wallets={btc.wallets} onChanged={btc.reload} />
        </Panel>

        <Panel
          title="What you owe"
          className="lg:col-span-12 xl:col-span-6"
          right={<Total value={netWorth.debt} />}
          note={
            <>
              <Link to="/app/debt/planner" className="text-accent hover:underline">Plan the payoff</Link>
              {" or "}
              <Link to="/app/debt/mortgage-calculator" className="text-accent hover:underline">work out a mortgage</Link>
            </>
          }
        >
          {owed.length === 0 && !accounts.loading ? <p className="text-sm text-muted">No cards or loans.</p> : null}
          {owed.length > 0 ? (
            <DataTable label="What you owe" columns={[{ label: "Account" }, { label: "Next payment", wide: true }, { label: "Rate", num: true, wide: true }, { label: "Balance", num: true }, ...(history ? [{ label: "30 days", num: true }] : [])]}>
              {owed.map((a) => {
                const linked = findLinkedBill(a, bills);
                // With no bill to say otherwise, nothing shows that a payment was missed.
                const due = dueUrgency(a, !linked || !isPastDue(linked.bill));
                const used = utilizationPercent(a);
                const interest = monthlyInterest(a);
                const moved = changeOf(a.id);
                return (
                  <tr key={a.id}>
                    <td>
                      <Link to={`/app/debt/${a.id}`} className="font-medium hover:underline">{a.name}</Link>
                      <span className="block text-xs text-muted">
                        {[CREDIT_ACCOUNT_TYPE_LABELS[a.type], used != null ? `${used.toFixed(0)}% of limit` : "", interest > 0 ? `${formatUsd(interest)} interest a month` : ""].filter(Boolean).join(" · ")}
                      </span>
                      {isPromotionActive(a) ? <span className="block text-xs text-muted">Promotional rate for {monthsUntilPromotionEnds(a)} more months</span> : null}
                      {isMinimumPaymentTrap(a) ? <span className="block text-xs text-error">The minimum barely covers the interest</span> : null}
                    </td>
                    <td className="max-sm:hidden">
                      <span className="whitespace-nowrap">{formatUsd(effectiveMonthlyPayment(a))}</span>
                      <span className={clsx("block text-xs", due.overdue ? "text-error" : "text-muted")}>
                        {due.overdue ? `${due.days} day${due.days === 1 ? "" : "s"} late` : due.days === 0 ? "Today" : `In ${due.days} day${due.days === 1 ? "" : "s"}`}
                      </span>
                    </td>
                    <td className="num max-sm:hidden">{(effectiveApr(a) * 100).toFixed(1)}%</td>
                    <td className="num">
                      <button type="button" className="hover:underline" title="Update the balance" onClick={() => setEditing({ kind: "statement", account: a })}>{formatUsd(a.currentBalance)}</button>
                    </td>
                    {history ? <Change of={moved?.amount} debt /> : null}
                  </tr>
                );
              })}
            </DataTable>
          ) : null}
        </Panel>
      </div>}

      <BankAccountEditor account={editing?.kind === "bank" ? editing.account : null} onClose={close} />
      <PhysicalCashSheet
        open={editing?.kind === "cash"}
        holding={editing?.kind === "cash" ? editing.holding : null}
        saving={cash.saving}
        onClose={close}
        onSave={async (values) => {
          const was = editing?.kind === "cash" ? editing.holding : null;
          const base = cash.holdings.find((h) => h.id === was?.id) ?? was;
          await cash.saveHolding({ id: base?.id ?? "", createdAt: base?.createdAt ?? 0, updatedAt: 0, ...values });
        }}
        onDelete={editing?.kind === "cash" && editing.holding ? () => cash.deleteHolding(editing.holding!) : undefined}
      />
      <BitcoinWalletSheet
        open={editing?.kind === "wallet"}
        wallet={editing?.kind === "wallet" ? editing.wallet : null}
        usdPerBtc={usdPerBtc}
        saving={btc.saving}
        onClose={close}
        onSave={async (values) => {
          const was = editing?.kind === "wallet" ? editing.wallet : null;
          const base = btc.wallets.find((w) => w.id === was?.id) ?? was;
          await btc.saveWallet({ id: base?.id ?? "", createdAt: base?.createdAt ?? 0, updatedAt: 0, nomoxcelRef: base?.nomoxcelRef, nomoxcelAsOf: base?.nomoxcelAsOf, ...values });
        }}
        onUnfollow={async (w) => {
          await follow(w.id, null);
          await btc.reload();
        }}
        onDelete={editing?.kind === "wallet" && editing.wallet ? () => btc.deleteWallet(editing.wallet!) : undefined}
      />
      <CreditAccountSheet
        open={editing?.kind === "debt"}
        account={null}
        saving={debt.saving}
        onClose={close}
        onSave={async (input) => {
          const saved = await debt.addAccount(input);
          if (saved.type === "MORTGAGE") setEditing({ kind: "goals", account: saved });
          else {
            close();
            navigate(`/app/debt/${saved.id}`);
          }
        }}
      />
      <UpdateBalanceSheet
        open={editing?.kind === "statement"}
        account={editing?.kind === "statement" ? editing.account : null}
        saving={debt.saving}
        onClose={close}
        onUpdate={async (id, input) => {
          await debt.updateStatement(id, input);
          close();
        }}
      />
      {editing?.kind === "goals" ? (
        <MortgageGoalsPrompt
          account={editing.account}
          existingGoals={goals.goals}
          saving={goals.saving}
          onSkip={() => navigate(`/app/debt/${editing.account.id}`)}
          onApply={async (next) => {
            for (const goal of next) await goals.saveGoal(goal);
            navigate(`/app/debt/${editing.account.id}`);
          }}
        />
      ) : null}
    </div>
  );
}

const plus = (n: number) => `${n > 0 ? "+" : ""}${formatUsd(n)}`;

function Line({ label, value }: { label: string; value: string }) {
  return (
    <div className="flex justify-between gap-3 py-1">
      <dt>{label}</dt>
      <dd className="font-mono tabular-nums">{value}</dd>
    </div>
  );
}

function Total({ value }: { value: number }) {
  return <span className="font-mono tabular-nums font-medium">{formatUsd(value)}</span>;
}

/** Up is good for what is owned, down for what is owed. The sign says which way it went. */
function Change({ of, debt }: { of?: number; debt?: boolean }) {
  const cents = of == null ? null : Math.round(of * 100) / 100;
  const good = cents != null && (debt ? cents < 0 : cents > 0);
  return <td className={clsx("num", !cents ? "text-muted" : good ? "text-moneyColor" : "text-error")}>{cents == null ? "—" : cents === 0 ? "No change" : plus(cents)}</td>;
}

function AddMenu({ onPick, label: name = "Add account", className }: { onPick: (e: Editing) => void; label?: string; className?: string }) {
  const [open, setOpen] = useState(false);
  const items: [string, Editing][] = [
    ["Bank or investment account", { kind: "bank", account: { id: "", name: "" } }],
    ["Card or loan", { kind: "debt" }],
    ["Physical cash", { kind: "cash", holding: null }],
    ["Bitcoin wallet", { kind: "wallet", wallet: null }],
  ];
  return (
    <div
      className={clsx("relative text-left", className)}
      onKeyDown={(e) => e.key === "Escape" && setOpen(false)}
      onBlur={(e) => !e.currentTarget.contains(e.relatedTarget) && setOpen(false)}
    >
      <button type="button" className="btn-primary text-sm" aria-expanded={open} onClick={() => setOpen((v) => !v)}>{name}</button>
      {open ? (
        <ul className="card absolute right-0 z-20 mt-2 w-60 py-1">
          {items.map(([label, what]) => (
            <li key={label}>
              <button type="button" className="w-full px-4 py-2.5 text-left text-sm hover:bg-surfaceVariant" onClick={() => { setOpen(false); onPick(what); }}>{label}</button>
            </li>
          ))}
        </ul>
      ) : null}
    </div>
  );
}
