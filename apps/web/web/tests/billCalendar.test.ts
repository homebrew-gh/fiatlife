import { describe, expect, it } from "vitest";
import type { Bill, BillWithSource } from "../src/lib/bill";
import { dueEntries, paidByMonth, stillToPay, yearChange, yearlyCost } from "../src/lib/billCalendar";
import { buildDebtPlan, parseSavedPlan } from "../src/lib/debtPlanner";
import { defaultGoal, goalMonthlyNeeded, goalMonthsToDate } from "../src/lib/goal";
import { parseHistory } from "../src/lib/netWorthHistory";

const at = (y: number, m: number, d: number) => new Date(y, m - 1, d, 12).getTime();
const NOW = at(2026, 12, 21);
const bill = (b: Partial<Bill>): BillWithSource => ({
  bill: { id: "b", name: "Water", amount: 60, frequency: "MONTHLY", dueDay: 28, createdAt: at(2025, 1, 1), ...b } as Bill,
  source: "NATIVE",
  dTag: "",
});
const seen = (b: BillWithSource, month: number, now = NOW) => dueEntries([b], [], month, now).map((e) => [new Date(e.date).getDate(), e.state, e.amount]);

describe("bills by day", () => {
  it("shows what is coming as due", () => {
    expect(seen(bill({ paymentHistory: [{ date: at(2026, 11, 28), amount: 58 }], lastPaidDate: at(2026, 11, 28) }), NOW)).toEqual([[28, "due", 60]]);
  });
  it("shows a payment against the date it was for, with what was paid", () => {
    const paid = bill({ dueDay: 5, paymentHistory: [{ date: at(2026, 12, 3), amount: 61.5 }], lastPaidDate: at(2026, 12, 3), isPaid: true });
    expect(seen(paid, NOW)).toEqual([[5, "paid", 61.5]]);
  });
  it("marks a date paid early as paid", () => {
    expect(seen(bill({ paymentHistory: [{ date: at(2026, 12, 20), amount: 60 }], lastPaidDate: at(2026, 12, 20), isPaid: true }), NOW)).toEqual([[28, "paid", 60]]);
  });
  it("marks only the date still owed as late", () => {
    const owed = bill({ dueDay: 10, paymentHistory: [{ date: at(2026, 11, 10), amount: 60 }], lastPaidDate: at(2026, 11, 10) });
    expect(seen(owed, NOW)).toEqual([[10, "late", 60]]);
    expect(seen(owed, at(2026, 10, 15))).toEqual([[10, "past", 60]]);
  });
  it("leaves out months before the bill was added", () => {
    expect(seen(bill({ createdAt: at(2026, 12, 1) }), at(2026, 10, 15))).toEqual([]);
  });
  it("shows every date of a weekly bill", () => {
    const weekly = bill({ frequency: "WEEKLY", initialPurchaseDateMillis: at(2026, 11, 30) });
    expect(dueEntries([weekly], [], at(2027, 1, 5), NOW).map((e) => new Date(e.date).getDate())).toEqual([4, 11, 18, 25]);
  });
  it("counts only what the household still pays", () => {
    const all = [bill({}), bill({ id: "c", coverage: "full" }), bill({ id: "d", coverage: "partial", coveredAmount: 20 })];
    expect(stillToPay(dueEntries(all, [], NOW, NOW))).toBe(100);
  });
});

describe("what a bill has cost", () => {
  it("adds payments up by month", () => {
    const months = paidByMonth(bill({ paymentHistory: [{ date: at(2026, 12, 1), amount: 5 }, { date: at(2026, 12, 9), amount: 7 }, { date: at(2025, 12, 9), amount: 99 }] }).bill, 12, NOW);
    expect(months).toHaveLength(12);
    expect(months[11]!.amount).toBe(12);
    expect(months.reduce((s, m) => s + m.amount, 0)).toBe(12);
  });
  it("compares with the same time last year, or not at all", () => {
    const history = [{ date: at(2025, 12, 1), amount: 50 }, { date: at(2026, 11, 28), amount: 60 }];
    expect(yearChange(bill({ paymentHistory: history }).bill)).toEqual({ now: 60, before: 50 });
    expect(yearChange(bill({ paymentHistory: history.slice(1) }).bill)).toBeNull();
  });
  it("counts a quarterly bill four times a year", () => {
    expect(yearlyCost(bill({ frequency: "QUARTERLY", initialPurchaseDateMillis: at(2024, 1, 28) }).bill, [], NOW)).toBe(240);
  });
});

describe("saved plans and goals", () => {
  it("reads a plan back, and starts afresh from anything else", () => {
    const plan = { strategy: "SNOWBALL" as const, extra: 200, perAccount: { a: 50 }, mortgage: true };
    expect(parseSavedPlan(JSON.stringify(plan))).toEqual(plan);
    for (const text of [undefined, "", "nonsense", "null"]) expect(parseSavedPlan(text).extra).toBe(0);
    expect(buildDebtPlan([], "AVALANCHE", 0).months).toBe(0);
  });
  it("says what makes a goal's date", () => {
    const goal = defaultGoal({ targetAmount: 1000, currentAmount: 400, targetDate: at(2027, 6, 1) });
    expect(goalMonthsToDate(goal, NOW)).toBe(6);
    expect(goalMonthlyNeeded(goal, NOW)).toBe(100);
    expect(goalMonthlyNeeded({ ...goal, targetDate: at(2026, 1, 1) }, NOW)).toBeNull();
  });
  it("turns a wallet's sats into dollars at the day's price", () => {
    const day = { total: "1", assets: "1", debt: "0" };
    const h = parseHistory({
      days: [{ date: "2026-12-20", ...day, bitcoin_sats: 200, bitcoin_usd: "100" }, { date: "2026-12-21", ...day, bitcoin_sats: 200, bitcoin_usd: null }],
      accounts: [{ id: "w", type: "btc_wallet", values: ["50", "50"] }, { id: "c", type: "bank_account", values: [null, "9.5"] }],
    });
    expect(h.accounts.get("w")).toEqual([25, null]);
    expect(h.accounts.get("c")).toEqual([null, 9.5]);
  });
});
