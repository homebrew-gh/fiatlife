/** Bank transactions and their categories (own server only, SCHEMA §2.18). Money is in dollars. */
import { useEffect, useState } from "react";
import { ALL_GENERAL_CATEGORIES, GENERAL_CATEGORY_LABELS } from "./bill";
import { personalKey, VARIABLE_CATEGORIES } from "./budget";
import { send } from "./server/http";
import { householdPath } from "./server/session";

export type Source = "person" | "rule" | "agent" | "match";
export type Part = { category: string; amount: number };
/** A CypherLog business or project. No name: CypherLog isn't answering, or no longer shows it. */
export type TxnLink = { ref: string; name: string | null; url: string | null; automatic: boolean };
export type Txn = {
  id: string;
  accountId: string;
  accountName: string;
  accountShared: boolean;
  /** `YYYY-MM-DD`. */
  date: string;
  pending: boolean;
  /** Negative is money out. */
  amount: number;
  /** What to call it: the bank's payee, or its description. */
  name: string;
  description: string;
  merchant: string;
  category: string | null;
  source: Source | null;
  splits: Part[] | null;
  billId: string | null;
  /** Whether FiatLife marked that bill paid by itself. */
  billAuto: boolean;
  /** Whether later charges like this one mark the bill paid by themselves. */
  marksNext: boolean;
  /** The bill's price, when this payment says it has changed. */
  oldPrice: number | null;
  /** The bill it looks like, and any others it could be. */
  suggestedBill: { id: string; name: string; amount: number; others: { id: string; name: string }[] } | null;
  links: { business: TxnLink | null; project: TxnLink | null };
};

export const INCOME = "INCOME";
export const TRANSFER = "TRANSFER";
export const HIDDEN = "HIDDEN";
export const SPLIT = "SPLIT";
/** Money out that has no category yet, in `/spending`. */
export const NONE = "NONE";

export type CategoryGroup = { label: string; items: { key: string; label: string }[] };

/** Every category a transaction can have, as a person picks from them. */
export function categoryGroups(people: { id: string; name: string }[]): CategoryGroup[] {
  const own = people.length > 1 ? people.map((p) => ({ key: personalKey(p.id), label: `${p.name}'s personal spending` })) : [];
  return [
    { label: "Spending", items: [...VARIABLE_CATEGORIES, ...own] },
    { label: "Bills", items: ALL_GENERAL_CATEGORIES.map((key) => ({ key, label: `${GENERAL_CATEGORY_LABELS[key]} bills` })) },
    { label: "Not spending", items: [{ key: INCOME, label: "Income" }, { key: TRANSFER, label: "Transfer or card payment" }, { key: HIDDEN, label: "Left out" }] },
  ];
}

export function categoryNames(people: { id: string; name: string }[]): Map<string, string> {
  return new Map([...categoryGroups(people).flatMap((g) => g.items.map((i) => [i.key, i.label] as const)), [SPLIT, "Split"], [NONE, "Not sorted yet"]]);
}

type RawLink = { ref: string; name: string | null; url: string | null; source: "person" | "rule" };
type Raw = {
  links?: { business?: RawLink; project?: RawLink };
  id: string; account_id: string; account_name: string | null; account_visibility?: string; date: string; pending: boolean; amount: string; description: string; payee: string; merchant: string;
  category: string | null; source: Source | null; splits: { category: string; amount: string }[] | null; bill_id: string | null; bill_auto: boolean; bill_marks_next: boolean; old_price: string | null;
  suggested_bill: { id: string; name: string; amount: string; others: { id: string; name: string }[] } | null;
};

const parseLink = (l?: RawLink): TxnLink | null => (l ? { ref: l.ref, name: l.name, url: l.url, automatic: l.source === "rule" } : null);

export function parseTxn(t: Raw): Txn {
  return {
    id: t.id,
    accountId: t.account_id,
    accountName: t.account_name ?? "",
    accountShared: t.account_visibility === "household",
    date: t.date,
    pending: t.pending,
    amount: Number(t.amount),
    name: t.payee || t.description || "No description",
    description: t.description,
    merchant: t.merchant,
    category: t.category,
    source: t.source,
    splits: t.splits?.map((p) => ({ category: p.category, amount: Number(p.amount) })) ?? null,
    billId: t.bill_id,
    billAuto: t.bill_auto,
    marksNext: t.bill_marks_next,
    oldPrice: t.old_price == null ? null : Number(t.old_price),
    suggestedBill: t.suggested_bill && { ...t.suggested_bill, amount: Number(t.suggested_bill.amount) },
    links: { business: parseLink(t.links?.business), project: parseLink(t.links?.project) },
  };
}

/** Whether someone has to look at it: no category, a bill it may have paid, or a bill's new price. */
export const needsLook = (t: Txn) => t.category == null || t.suggestedBill != null || t.oldPrice != null;

/** What a transaction adds to each category: a purchase counts up, a refund down. */
export function parts(t: Txn): Part[] {
  const sign = t.amount < 0 ? 1 : -1;
  if (t.splits) return t.splits.map((p) => ({ category: p.category, amount: p.amount * sign }));
  return t.category ? [{ category: t.category, amount: -t.amount }] : [];
}

/** Totals by category, in whole cents. */
export function totals(list: Txn[]): Map<string, number> {
  const cents = new Map<string, number>();
  for (const t of list) for (const p of parts(t)) cents.set(p.category, (cents.get(p.category) ?? 0) + Math.round(p.amount * 100));
  return new Map([...cents].map(([k, v]) => [k, v / 100]));
}

const iso = (d: Date) => `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, "0")}-${String(d.getDate()).padStart(2, "0")}`;

export type Period = "last" | "this" | "quarter" | "year";
/** The first and last day of a period, as the bank's dates are written. */
export function periodDays(period: Period, now: number): { from: string; to: string } {
  const d = new Date(now);
  const [y, m] = [d.getFullYear(), d.getMonth()];
  if (period === "last") return { from: iso(new Date(y, m - 1, 1)), to: iso(new Date(y, m, 0)) };
  const from = period === "this" ? new Date(y, m, 1) : period === "quarter" ? new Date(y, m - 2, 1) : new Date(y, 0, 1);
  // Banks can date a transaction ahead.
  return { from: iso(from), to: iso(new Date(y, m + 1, 0)) };
}

/** Everyday spending added up day by day, for the budget's variable lines without saving. */
export function pace(list: Txn[], month: string, days: number): number[] {
  const counts = (c: string) => c !== "SAVINGS" && (VARIABLE_CATEGORIES.some((v) => v.key === c) || c.startsWith("PERSONAL_SPENDING:"));
  const by = new Array<number>(days).fill(0);
  for (const t of list) {
    if (!t.date.startsWith(month)) continue;
    const day = Number(t.date.slice(8)) - 1;
    for (const p of parts(t)) if (counts(p.category) && day < days) by[day]! += Math.round(p.amount * 100);
  }
  let sum = 0;
  return by.map((c) => (sum += c) / 100);
}

/** One spreadsheet row per transaction, or per part of a split one. */
export function toCsv(list: Txn[], names: Map<string, string>): string {
  // A cell that starts like a formula is one to a spreadsheet, and banks' text comes from outside.
  const cell = (v: string) => (/^[=+\-@\t\r]/.test(v) ? `"'${v.replace(/"/g, '""')}"` : /[",\n]/.test(v) ? `"${v.replace(/"/g, '""')}"` : v);
  const label = (c: string | null) => (c ? (names.get(c) ?? c) : "");
  const rows = list.flatMap((t) =>
    (t.splits ? t.splits.map((p) => ({ category: p.category as string | null, amount: p.amount * Math.sign(t.amount) })) : [{ category: t.category, amount: t.amount }]).map((p) =>
      [t.date, cell(t.name), cell(t.description), cell(label(p.category)), cell(t.accountName), p.amount.toFixed(2), t.pending ? "pending" : ""].join(","),
    ),
  );
  return ["Date,Name,Bank description,Category,Account,Amount,Status", ...rows].join("\r\n") + "\r\n";
}

// ---- The server ----

export async function listTransactions(q: Record<string, string>): Promise<Txn[]> {
  const out: Txn[] = [];
  let cursor = "";
  do {
    const query = new URLSearchParams({ ...q, limit: "500", ...(cursor ? { cursor } : {}) });
    const page = await send<{ transactions: Raw[]; next_cursor: string | null }>(householdPath(`/transactions?${query}`));
    out.push(...page.transactions.map(parseTxn));
    cursor = page.next_cursor ?? "";
  } while (cursor);
  return out;
}

/** One transaction by its id, or null when there is none this person can see. */
export const getTransaction = async (id: string) => (await listTransactions({ id }))[0] ?? null;

export const categorize = (ids: string[], category: string | null) =>
  send<{ changed: number }>(householdPath("/transactions/categorize"), { json: { items: ids.map((id) => ({ id, category })) } });
export const split = (id: string, list: Part[]) =>
  send<Raw>(householdPath(`/transactions/${id}/split`), { json: { splits: list.map((p) => ({ category: p.category, amount: p.amount.toFixed(2) })) } });
export const setBill = (id: string, billId: string | null) => send<Raw>(householdPath(`/transactions/${id}/bill`), { json: { bill_id: billId } });
/** What it came to is the bill's price now, or (false) the price stays as it was. */
export const setPrice = (id: string, update: boolean) => send<Raw>(householdPath(`/transactions/${id}/price`), { json: { update } });

export type Rule = { id: string; merchant: string; category: string; made_by: string; label: string | null; count: number };
export const listRules = async () => (await send<{ rules: Rule[] }>(householdPath("/transaction-rules"))).rules;
export const saveRule = (merchant: string, category: string) => send<Rule>(householdPath("/transaction-rules"), { json: { merchant, category } });
export const deleteRule = (id: string) => send<void>(householdPath(`/transaction-rules/${id}`), { method: "DELETE" });

export type Batch = { id: string; label: string | null; created_utc: string; last_utc: string; count: number };
export const listBatches = async () => (await send<{ batches: Batch[] }>(householdPath("/transactions/batches"))).batches;
export const undoBatch = (id: string) => send<{ changed: number }>(householdPath(`/transactions/batches/${id}/undo`), { method: "POST", json: {} });

export type SpendingMonth = { month: string; income: number; unsorted: number; categories: Map<string, number> };
export async function listSpending(months: number): Promise<SpendingMonth[]> {
  const a = await send<{ months: { month: string; income: string; unsorted: number; categories: Record<string, string> }[] }>(householdPath(`/spending?months=${months}`));
  return a.months.map((m) => ({ month: m.month, income: Number(m.income), unsorted: m.unsorted, categories: new Map(Object.entries(m.categories).map(([k, v]) => [k, Number(v)])) }));
}

/** The transactions of some days; null until they are known. The last answer stays while the next loads. */
export function useTransactions(from: string, to: string, person: string | null, fresh: unknown): { list: Txn[] | null; error: string | null } {
  const [got, setGot] = useState<{ list: Txn[] | null; error: string | null }>({ list: null, error: null });
  useEffect(() => {
    let live = true;
    listTransactions({ from, to, ...(person ? { owner: person } : {}) }).then(
      (list) => live && setGot({ list, error: null }),
      (e: Error) => live && setGot((g) => ({ list: g.list, error: e.message })),
    );
    return () => {
      live = false;
    };
  }, [from, to, person, fresh]);
  return got;
}
