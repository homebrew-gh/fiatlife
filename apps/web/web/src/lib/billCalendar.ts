/** Bills day by day, and what each has cost over time. */
import {
  carriedAmount,
  dueDatesInMonth,
  isPastDue,
  lastDueDateMillis,
  upcomingDueDates,
  type Bill,
  type BillPayment,
  type BillWithSource,
} from "./bill";
import type { CreditAccount } from "./creditAccount";
import { billDisplayAmount } from "./dashboard";

const DAY_MS = 86_400_000;

/** `past` is a date gone by with no payment written down, other than the one still owed. */
export type DueState = "paid" | "late" | "due" | "past";
export type DueEntry = { item: BillWithSource; date: number; amount: number; state: DueState };

function startOfDay(ms: number): number {
  const d = new Date(ms);
  d.setHours(0, 0, 0, 0);
  return d.getTime();
}

/** How far from its due date a payment can be and still be for that date. */
function reach(bill: Bill): number {
  const unit = bill.recurrenceUnit;
  const every = Math.max(1, bill.recurrenceIntervalCount ?? 1);
  const days = unit === "DAY" ? every : unit === "WEEK" ? every * 7 : unit ? 30 : bill.frequency === "WEEKLY" ? 7 : bill.frequency === "BIWEEKLY" ? 14 : 30;
  return (Math.min(30, days) / 2) * DAY_MS;
}

function closestPayment(bill: Bill, date: number, within: number): BillPayment | null {
  let best: BillPayment | null = null;
  for (const p of bill.paymentHistory ?? []) {
    const off = Math.abs(startOfDay(p.date) - date);
    if (p.amount > 0 && off <= within && (!best || off < Math.abs(startOfDay(best.date) - date))) best = p;
  }
  return best;
}

/** Every bill due in the month that holds `anchor`, by date. */
export function dueEntries(items: BillWithSource[], creditAccounts: CreditAccount[], anchor: number, now = Date.now()): DueEntry[] {
  const today = startOfDay(now);
  const entries: DueEntry[] = [];
  for (const item of items) {
    const { bill } = item;
    const added = startOfDay(bill.initialPurchaseDateMillis ?? bill.createdAt ?? 0);
    const owed = isPastDue(bill, now) ? startOfDay(lastDueDateMillis(bill, now) ?? 0) : null;
    for (const due of dueDatesInMonth(bill, anchor)) {
      const date = startOfDay(due);
      const paid = closestPayment(bill, date, reach(bill));
      let state: DueState;
      if (date >= today) state = upcomingDueDates(bill, date + DAY_MS - 1, now).some((d) => startOfDay(d) === date) ? "due" : "paid";
      // A payment close to the date is for it, even one made a few days early.
      else if (paid) state = "paid";
      else if (date === owed) state = "late";
      else if (date < added) continue;
      else state = "past";
      entries.push({ item, date, state, amount: state === "paid" && paid ? paid.amount : billDisplayAmount(bill, creditAccounts) });
    }
  }
  return entries.sort((a, b) => a.date - b.date || b.amount - a.amount);
}

/** What the household still has to pay of these. */
export function stillToPay(entries: DueEntry[]): number {
  return entries.reduce((sum, e) => sum + (e.state === "due" || e.state === "late" ? carriedAmount(e.item.bill, e.amount) : 0), 0);
}

export type MonthPaid = { month: number; amount: number };

/** What was paid in each of the last `count` months, this one last. */
export function paidByMonth(bill: Bill, count = 12, now = Date.now()): MonthPaid[] {
  const d = new Date(now);
  return Array.from({ length: count }, (_, i) => {
    const from = new Date(d.getFullYear(), d.getMonth() - count + 1 + i, 1).getTime();
    const to = new Date(d.getFullYear(), d.getMonth() - count + 2 + i, 1).getTime();
    return { month: from, amount: (bill.paymentHistory ?? []).reduce((s, p) => s + (p.date >= from && p.date < to ? p.amount : 0), 0) };
  });
}

/** The last payment against the one a year before it, when both are known. */
export function yearChange(bill: Bill): { now: number; before: number } | null {
  const last = (bill.paymentHistory ?? []).reduce<BillPayment | null>((a, p) => (p.amount > 0 && (!a || p.date > a.date) ? p : a), null);
  if (!last) return null;
  const d = new Date(startOfDay(last.date));
  d.setFullYear(d.getFullYear() - 1);
  const before = closestPayment(bill, d.getTime(), 20 * DAY_MS);
  return before ? { now: last.amount, before: before.amount } : null;
}

/** What a bill costs over this year, as the household carries it. */
export function yearlyCost(bill: Bill, creditAccounts: CreditAccount[], now = Date.now()): number {
  const year = new Date(now).getFullYear();
  let times = 0;
  for (let m = 0; m < 12; m++) times += dueDatesInMonth(bill, new Date(year, m, 15).getTime()).length;
  return times * carriedAmount(bill, billDisplayAmount(bill, creditAccounts));
}
