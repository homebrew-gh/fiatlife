/** The answers every FiatLife program is held to (`docs/vectors/`, SCHEMA §6.1), given to this app's own sums. */
import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";
import type { BankAccount } from "../src/lib/bankAccount";
import type { Bill } from "../src/lib/bill";
import { dueOccurrencesInMonth, formatDueCountdown, isPastDue, nextDueDateMillis } from "../src/lib/billSchedule";
import type { BitcoinWallet } from "../src/lib/bitcoin";
import type { CreditAccount } from "../src/lib/creditAccount";
import { computeNetWorth } from "../src/lib/netWorth";
import type { PhysicalCash } from "../src/lib/physicalCash";
import { fromDate, toDate, toScreen, type Ids, type Row } from "../src/lib/server/map";

type Case = { name: string; today: string; added?: string; rule?: string; bill: Record<string, unknown>; payments: { paid_date: string; amount: string }[]; next_due_date: string | null };
const ids: Ids = { shown: (id) => id, stored: (id) => id };
const read = (name: string) => JSON.parse(readFileSync(new URL(`../../../../docs/vectors/${name}`, import.meta.url), "utf8")).cases;
const cases: Case[] = read("bill_schedule.json");

const asBill = (c: Case): Bill => ({
  ...(toScreen("bill", { id: "b", name: "b", ...c.bill } as unknown as Row, ids) as unknown as Bill),
  linkedCreditAccountId: c.bill.credit_account_id as string | undefined,
  createdAt: fromDate(c.added ?? "2025-01-01")!,
  paymentHistory: c.payments.map((p) => ({ date: fromDate(p.paid_date)!, amount: Number(p.amount) })),
});
/** Some time into the day, as the app is used. */
const noon = (day: string) => fromDate(day)! + 12 * 3600_000;

describe("bill due dates", () => {
  it("has every kind of case", () => {
    expect(cases.length).toBeGreaterThanOrEqual(500);
    expect(new Set(cases.map((c) => c.rule))).toEqual(new Set([undefined, "month_end", "weekly_without_a_date", "months_without_a_date", "never_due_before_added"]));
  });
  it.each([undefined, "month_end", "weekly_without_a_date", "months_without_a_date", "never_due_before_added"])("rule: %s", (rule) => {
    const bad = cases.filter((c) => c.rule === rule).flatMap((c) => {
      const next = nextDueDateMillis(asBill(c), noon(c.today));
      const got = next == null ? null : toDate(next);
      return got === c.next_due_date ? [] : [`${c.name}: got ${got}, want ${c.next_due_date}`];
    });
    expect(bad, `${bad.length} disagree`).toEqual([]);
  });
});

describe("what follows from the due date", () => {
  const bill = (over: Partial<Bill>): Bill => ({ id: "b", name: "b", amount: 10, frequency: "MONTHLY", dueDay: 31, isRecurring: true, createdAt: fromDate("2026-01-10")!, ...over });

  it("a monthly bill counts in the totals from the month it was added", () => {
    const months = Array.from({ length: 12 }, (_, m) => dueOccurrencesInMonth(bill({ dueDay: 5 }), new Date(2026, m, 1).getTime()));
    expect(months).toEqual(Array(12).fill(1));
  });

  it("a bill on the 31st is due once in every month of the year", () => {
    const b = bill({ initialPurchaseDateMillis: fromDate("2025-10-31")! });
    expect(Array.from({ length: 12 }, (_, m) => dueOccurrencesInMonth(b, new Date(2026, m, 1).getTime()))).toEqual(Array(12).fill(1));
  });
  it("a quarterly bill with no dates is due four times a year, counted from the day it was added", () => {
    const b = bill({ frequency: "QUARTERLY", dueDay: 15 });
    expect(Array.from({ length: 12 }, (_, m) => dueOccurrencesInMonth(b, new Date(2026, m, 1).getTime()))).toEqual([1, 0, 0, 1, 0, 0, 1, 0, 0, 1, 0, 0]);
  });
  it("and isn't due in months before it was added", () => {
    const b = bill({ frequency: "QUARTERLY", dueDay: 15, createdAt: fromDate("2026-04-02")! });
    expect(dueOccurrencesInMonth(b, new Date(2026, 0, 1).getTime())).toBe(0);
  });
  it("a new weekly bill isn't past due before its first due day, and is after it", () => {
    const b = bill({ frequency: "WEEKLY", dueDay: 15 });
    expect(isPastDue(b, noon("2026-01-12"))).toBe(false);
    expect(formatDueCountdown(b, noon("2026-01-17"))).toBe("Past due");
    expect(isPastDue(b, noon("2026-01-17"))).toBe(true);
  });
  it("last month's bill for the 31st, unpaid, is past due on the 1st", () => {
    expect(isPastDue(bill({ createdAt: fromDate("2026-01-10")! }), noon("2026-03-01"))).toBe(true);
  });
});

it("net worth", () => {
  const usd = (n: number | null) => (n ?? 0).toFixed(2);
  const list = <T,>(type: string, rows: Row[]) => rows.map((r, i) => toScreen(type, { ...r, id: String(i), name: String(i) } as Row, ids) as unknown as T);
  const all = read("net_worth.json") as { name: string; btc_usd: string | null; expect: Row; [k: string]: unknown }[];
  expect(all.length).toBeGreaterThanOrEqual(40);
  for (const c of all) {
    const n = computeNetWorth({
      bankAccounts: list<BankAccount>("bank_account", c.bank_accounts as Row[]),
      wallets: list<BitcoinWallet>("btc_wallet", c.btc_wallets as Row[]),
      physicalCash: list<PhysicalCash>("cash_holding", c.cash_holdings as Row[]),
      creditAccounts: list<CreditAccount>("credit_account", c.credit_accounts as Row[]),
      usdPerBtc: c.btc_usd == null ? null : Number(c.btc_usd),
    });
    const { cash, physical_cash, invested, bitcoin_sats, home_value, mortgage_debt, other_debt, assets, debt, total } = c.expect;
    expect(
      { cash: usd(n.cash), physical_cash: usd(n.physicalCash), invested: usd(n.invested), bitcoin_sats: n.bitcoinSats, home_value: usd(n.homeValue), mortgage_debt: usd(n.mortgageDebt), other_debt: usd(n.otherDebt), assets: usd(n.assets), debt: usd(n.debt), total: usd(n.total) },
      c.name,
    ).toEqual({ cash, physical_cash, invested, bitcoin_sats, home_value, mortgage_debt, other_debt, assets, debt, total });
  }
});
