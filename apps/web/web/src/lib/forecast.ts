/** What checking is expected to hold over the coming weeks, from paydays, bills and card payments. */
import { bankAccountType, type BankAccount } from "./bankAccount";
import { carriedAmount, isCreditOrLoan, isPastDue, upcomingDueDates, type Bill } from "./bill";
import { billDisplayAmount } from "./dashboard";
import { effectiveAmountDue, isRevolvingType, type CreditAccount } from "./creditAccount";
import { calculatePaycheck, enumeratePaydays, resolvePaydayAnchor, type SalaryConfig } from "./salary";

export type ForecastEvent = {
  date: number;
  label: string;
  /** Negative when money leaves. */
  amount: number;
  kind: "pay" | "bill" | "debt";
  /** Opens the bill or the account. */
  to?: string;
  overdue?: boolean;
};

export type Forecast = {
  start: number;
  events: ForecastEvent[];
  days: { date: number; balance: number }[];
  low: { date: number; balance: number };
};

function startOfDay(ms: number): number {
  const d = new Date(ms);
  d.setHours(0, 0, 0, 0);
  return d.getTime();
}

function addDays(ms: number, n: number): number {
  const d = new Date(ms);
  d.setDate(d.getDate() + n);
  return d.getTime();
}

/** What one paycheck adds to checking: all of it, less deposits sent to savings or investments. */
export function netToChecking(pay: SalaryConfig, checking: BankAccount[] = [], asOf = Date.now()): number {
  const calc = calculatePaycheck({ ...pay, overtimeHours: 0 }, asOf, pay);
  const names = new Set(checking.map((a) => a.name.trim().toLowerCase()));
  const elsewhere = calc.depositAllocations
    .filter(({ deposit }) => !names.has(deposit.accountName.trim().toLowerCase()))
    .filter(({ deposit }) => /sav|invest|retire|broker|ira|401|hsa/i.test(`${deposit.accountType ?? ""} ${deposit.accountName}`))
    .reduce((sum, a) => sum + a.calculatedAmount, 0);
  return Math.max(0, calc.netPay - elsewhere);
}

/** Paydays after today, through [until]. None when the pay has no known dates. */
export function upcomingPaydays(pay: SalaryConfig, until: number, now = Date.now()): number[] {
  const from = addDays(startOfDay(now), 1);
  const weekly = pay.payFrequency === "WEEKLY" || pay.payFrequency === "BIWEEKLY";
  const anchor = resolvePaydayAnchor(pay, new Date(now).getFullYear(), now) ?? (weekly ? null : from);
  return anchor == null ? [] : enumeratePaydays(anchor, pay.payFrequency, from, until);
}

/** A card paid in full owes nothing known after its next payment; the rest repeat. */
function repeats(account: CreditAccount | undefined): boolean {
  return !account || !(isRevolvingType(account.type) && account.minimumPaymentType === "FULL_BALANCE");
}

export function buildForecast(input: {
  bankAccounts: BankAccount[];
  bills: Bill[];
  creditAccounts: CreditAccount[];
  pays: { name?: string; pay: SalaryConfig }[];
  days?: number;
  now?: number;
}): Forecast | null {
  const now = input.now ?? Date.now();
  const checking = input.bankAccounts.filter((a) => bankAccountType(a) === "CHECKING" && a.balance != null);
  if (checking.length === 0) return null;
  const checkingIds = new Set(checking.map((a) => a.id));
  const today = startOfDay(now);
  const until = addDays(today, input.days ?? 42);
  const events: ForecastEvent[] = [];

  for (const { name, pay } of input.pays) {
    const amount = netToChecking(pay, checking, now);
    if (amount <= 0) continue;
    for (const date of upcomingPaydays(pay, until, now)) {
      events.push({ date: startOfDay(date), label: name ? `${name}'s paycheck` : "Paycheck", amount, kind: "pay" });
    }
  }

  const accountOf = (b: Bill) => input.creditAccounts.find((a) => a.id === b.linkedCreditAccountId || a.linkedBillId === b.id);
  for (const bill of input.bills) {
    // What a card pays shows up in that card's own payment.
    if (bill.isCancelled || bill.payFromCreditAccountId) continue;
    if (bill.payFromBankAccountId && !checkingIds.has(bill.payFromBankAccountId)) continue;
    const account = accountOf(bill);
    const amount = carriedAmount(bill, billDisplayAmount(bill, input.creditAccounts));
    if (amount <= 0) continue;
    const event = { label: bill.name, amount: -amount, kind: isCreditOrLoan(bill) ? ("debt" as const) : ("bill" as const), to: `/app/bills/${bill.id}` };
    // An overdue autopay bill has most likely left the account already.
    if (isPastDue(bill, now) && !bill.autoPay) events.push({ ...event, date: today, overdue: true });
    const dates = upcomingDueDates(bill, until, now);
    for (const date of repeats(account) ? dates : dates.slice(0, 1)) events.push({ ...event, date: startOfDay(date) });
  }

  const billed = new Set(input.bills.filter((b) => !b.isCancelled).map((b) => accountOf(b)?.id));
  for (const account of input.creditAccounts) {
    const amount = effectiveAmountDue(account, now);
    if (billed.has(account.id) || amount <= 0) continue;
    const first = new Date(today);
    for (let m = 0; m < 14; m++) {
      const last = new Date(first.getFullYear(), first.getMonth() + m + 1, 0).getDate();
      const date = new Date(first.getFullYear(), first.getMonth() + m, Math.min(Math.max(1, account.dueDay), last)).getTime();
      if (date < today) continue;
      if (date > until) break;
      events.push({ date, label: account.name, amount: -amount, kind: "debt", to: `/app/debt/${account.id}` });
      if (!repeats(account)) break;
    }
  }
  // Money out first: a payday the same day may land after the bill.
  events.sort((a, b) => a.date - b.date || a.amount - b.amount);

  const start = checking.reduce((sum, a) => sum + (a.balance ?? 0), 0);
  const days: Forecast["days"] = [];
  let balance = start;
  let i = 0;
  for (let date = today; date <= until; date = addDays(date, 1)) {
    for (; i < events.length && events[i]!.date <= date; i++) balance += events[i]!.amount;
    days.push({ date, balance });
  }
  const low = days.reduce((a, b) => (b.balance < a.balance ? b : a));
  return { start, events, days, low };
}
