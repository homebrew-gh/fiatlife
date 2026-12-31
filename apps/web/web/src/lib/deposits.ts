/**
 * Where paychecks go (SCHEMA §2.12). Android has the same rules in `domain/model/Deposits.kt`.
 * None of this changes a balance: the bank, NoMoXcel or the person says what an account holds.
 */
import { bankAccountType, type BankAccount } from "./bankAccount";
import type { BitcoinWallet } from "./bitcoin";
import { calculateDepositAllocations, calculatePaycheck, computeMonthlyTakeHome, monthBoundsFromAnchor, type DirectDeposit, type GoesTo, type PaycheckDeposit, type PaycheckLogEntry, type SalaryConfig } from "./salary";

export const GOES_TO_LABELS: Record<GoesTo, string> = {
  CHECKING: "Checking",
  SAVINGS: "Savings",
  INVESTMENT: "Investments",
  BITCOIN: "Bitcoin",
  OTHER: "Somewhere else",
};

/** An account pay can be sent to. */
export type Place = { id: string; name: string; goesTo: GoesTo };

export function placesFrom(accounts: BankAccount[], wallets: BitcoinWallet[] = []): Place[] {
  const kind = (a: BankAccount): GoesTo => {
    const type = bankAccountType(a);
    return type === "CHECKING" || type === "SAVINGS" ? type : "INVESTMENT";
  };
  return [...accounts.map((a) => ({ id: a.id, name: a.name, goesTo: kind(a) })), ...wallets.map((w) => ({ id: w.id, name: w.name, goesTo: "BITCOIN" as const }))];
}

const key = (name: string) => name.trim().toLowerCase();

/** Where a deposit goes: its account as it is now, else what was chosen, else what the name suggests. */
export function placeOf(d: Pick<DirectDeposit, "accountName" | "accountType" | "goesTo" | "accountId">, places: Place[]): { id: string | null; name: string; goesTo: GoesTo } {
  const account = places.find((p) => p.id === d.accountId) ?? places.find((p) => key(p.name) === key(d.accountName) && (!d.goesTo || d.goesTo === p.goesTo));
  if (account) return account;
  const as = (goesTo: GoesTo) => ({ id: null, name: d.accountName || "Unnamed account", goesTo });
  if (d.goesTo) return as(d.goesTo);
  const type = d.accountType ?? "CHECKING";
  if (type === "OTHER" || type === "INVESTMENT") return as(type);
  if (type !== "CHECKING") return as("SAVINGS");
  // Checking was the default, so the name can know better.
  if (/\b(river|bitcoin|btc|sats|strike|swan)\b/i.test(d.accountName)) return as("BITCOIN");
  if (/invest|retire|broker|\bira\b|401|\bhsa\b/i.test(d.accountName)) return as("INVESTMENT");
  return as(/saving/i.test(d.accountName) ? "SAVINGS" : "CHECKING");
}

/** Money put away rather than kept to spend. */
export const isSaved = (goesTo: GoesTo) => goesTo === "SAVINGS" || goesTo === "INVESTMENT" || goesTo === "BITCOIN";

const cents = (n: number) => Math.round(n * 100) / 100;
const sum = (list: { amount: number }[]) => cents(list.reduce((s, d) => s + d.amount, 0));

/** A paycheck split the usual way, in whole cents. */
export function usualDeposits(deposits: DirectDeposit[], netPay: number): PaycheckDeposit[] {
  const net = cents(Math.max(0, netPay));
  const list = calculateDepositAllocations(deposits, net).map(({ deposit: d, calculatedAmount }) => ({
    id: d.id,
    accountName: d.accountName,
    goesTo: placeOf(d, []).goesTo,
    ...(d.accountId ? { accountId: d.accountId } : {}),
    amount: cents(calculatedAmount),
  }));
  const rest = deposits.find((d) => d.isRemainder)?.id;
  return takeRest(list, rest, net).filter((d) => d.amount > 0 || d.id === rest);
}

/** `list` with one deposit, `rest`, getting whatever the others leave. */
export function takeRest(list: PaycheckDeposit[], rest: string | undefined, net: number): PaycheckDeposit[] {
  return list.map((d) => (d.id === rest ? { ...d, amount: Math.max(0, cents(net - sum(list.filter((x) => x.id !== rest)))) } : d));
}

/** Pay the deposits leave out. Negative when they come to more than the pay. */
export const unassigned = (list: PaycheckDeposit[], net: number) => cents(net - sum(list));

/**
 * An agent's deposits, tied to the usual ones by name, or by the bank a paystub prints instead
 * (River's pay goes to a partner bank). A bank two of them share says nothing.
 */
export function matchUsual(list: PaycheckDeposit[], usual: DirectDeposit[], places: Place[]): PaycheckDeposit[] {
  return list.map((d) => {
    const name = key(d.accountName);
    const byBank = usual.filter((x) => key(x.bankName ?? "") && name.includes(key(x.bankName)));
    const u = usual.find((x) => key(x.accountName) === name || (x.accountId && key(placeOf(x, places).name) === name)) ?? (byBank.length === 1 ? byBank[0] : undefined);
    const place = placeOf(u ?? d, places);
    return { ...d, id: u?.id ?? d.id, accountName: place.name, goesTo: place.goesTo, ...(place.id ? { accountId: place.id } : {}) };
  });
}

export const isRecorded = (e: PaycheckLogEntry) => (e.deposits ?? []).length > 0;

export type PlaceTotal = { key: string; name: string; goesTo: GoesTo; amount: number };

/** What each place got from some paychecks, most first, and the paychecks that don't say. */
export function depositTotals(logs: PaycheckLogEntry[], places: Place[]): { places: PlaceTotal[]; unrecorded: PaycheckLogEntry[]; unassigned: number } {
  const by = new Map<string, PlaceTotal>();
  let left = 0;
  for (const e of logs) {
    if (!isRecorded(e)) continue;
    left += Math.max(0, unassigned(e.deposits!, e.netPay));
    for (const d of e.deposits!) {
      const p = placeOf(d, places);
      const k = p.id ?? `${p.goesTo}:${key(p.name)}`;
      const t = by.get(k);
      if (t) t.amount = cents(t.amount + d.amount);
      else by.set(k, { key: k, name: p.name, goesTo: p.goesTo, amount: d.amount });
    }
  }
  return {
    places: [...by.values()].filter((p) => p.amount > 0).sort((a, b) => b.amount - a.amount),
    unrecorded: logs.filter((e) => !isRecorded(e) && e.netPay > 0),
    unassigned: cents(left),
  };
}

/** The usual split on some paychecks that don't say where they went. */
export function fillDeposits(config: SalaryConfig, ids: Set<string>): SalaryConfig {
  return { ...config, paycheckLog: (config.paycheckLog ?? []).map((e) => (ids.has(e.id) && !isRecorded(e) ? { ...e, deposits: usualDeposits(config.directDeposits, e.netPay) } : e)) };
}

/** Pay sent straight to savings, investments and bitcoin this month: so far, and with the paydays to come. */
export function savedFromPay(config: SalaryConfig, places: Place[], now = Date.now()): { soFar: number; expected: number } {
  const saved = (list: PaycheckDeposit[]) => sum(list.filter((d) => isSaved(placeOf(d, places).goesTo)));
  const { start, end } = monthBoundsFromAnchor(now);
  const soFar = (config.paycheckLog ?? []).filter((e) => e.payDate >= start && e.payDate <= end).reduce((s, e) => s + saved(e.deposits ?? []), 0);
  const toCome = computeMonthlyTakeHome(config, now, now).remainingPaycheckCount;
  const usual = toCome > 0 ? saved(usualDeposits(config.directDeposits, calculatePaycheck({ ...config, overtimeHours: 0 }, now, config).netPay)) : 0;
  return { soFar: cents(soFar), expected: cents(soFar + toCome * usual) };
}
