/**
 * The screens keep the record shapes they have always had (`Bill`, `SalaryConfig`, …). This turns
 * them into the server's columns and back (SCHEMA §2, §8.4), one table per record type.
 *
 * Money crosses as strings of dollars and cents, calendar dates as YYYY-MM-DD (the screens hold
 * local midnight in milliseconds), instants as ISO 8601 UTC.
 */

export type Json = Record<string, unknown>;
export type Row = Json & { id: string; version: number; created_utc: string; updated_utc: string; files?: FileRow[] };
export type FileRow = { id: string; role: string; sha256: string; name: string | null; status: string; meta: Json };

type Kind = "text" | "money" | "date" | "instant" | "plain" | "list" | /** A list whose items name an account. */ "places" | { ref: string };
/** [the screen's key, the server's column, kind, may be empty] */
type Col = readonly [string, string, Kind, boolean?];

const ref = (t: string): Kind => ({ ref: t });

export type TypeMap = {
  plural: string;
  cols: readonly Col[];
};

const need = (kind: Kind, ...names: string[]): Col[] => names.map((n) => [n, snake(n), kind] as const);
const opt = (kind: Kind, ...names: string[]): Col[] => names.map((n) => [n, snake(n), kind, true] as const);

function snake(s: string): string {
  return s.replace(/[A-Z]/g, (c) => `_${c.toLowerCase()}`);
}

export const TYPES: Record<string, TypeMap> = {
  company: {
    plural: "companies",
    cols: [...need("text", "name"), ["linkedBillId", "linked_bill_id", ref("bill"), true], ...need("plain", "isArchived")],
  },
  bill: {
    plural: "bills",
    cols: [
      ...need("text", "name"),
      ...need("money", "amount"),
      ...need("plain", "subcategory", "frequency", "dueDay", "autoPay", "recurrenceIntervalCount", "isRecurring", "isCancelled", "isPaid"),
      ["category", "legacy_category", "text", true],
      ["renewalDateMillis", "renewal_date", "date", true],
      ["initialPurchaseDateMillis", "initial_purchase_date", "date", true],
      ["rateValidUntilMillis", "rate_valid_until", "date", true],
      ["lastPaidDate", "last_paid_date", "date", true],
      ["cancelledAt", "cancelled_utc", "instant", true],
      ...opt("plain", "recurrenceUnit", "creditCardDetails"),
      ...opt("text", "recurrenceTimezone", "accountName", "notes", "billerName"),
      ...need("list", "statusHistory"),
      ...opt("text", "personUserId", "coveredBy"),
      ...need("plain", "coverage"),
      ...opt("money", "coveredAmount"),
      ["linkedBillerId", "company_id", ref("company"), true],
      ["linkedCreditAccountId", "credit_account_id", ref("credit_account"), true],
      ["payFromBankAccountId", "pay_from_bank_account_id", ref("bank_account"), true],
      ["payFromCreditAccountId", "pay_from_credit_account_id", ref("credit_account"), true],
    ],
  },
  bill_payment: { plural: "bill-payments", cols: [["date", "paid_date", "date"], ...need("money", "amount")] },
  credit_account: {
    plural: "credit-accounts",
    cols: [
      ...need("text", "name"),
      ["type", "account_type", "plain"],
      ...opt("text", "institution", "accountNumberLast4", "notes", "simplefinAccountKey"),
      ...need("plain", "apr", "deferredInterest", "dueDay", "minimumPaymentType", "minimumPaymentValue", "annualFeeFrequency"),
      ...need("plain", "propertyTaxEscrowed", "homeInsuranceEscrowed", "hoaEscrowed", "pmiEscrowed"),
      ...opt("plain", "standardApr", "promotionalApr", "promotionAppliesTo", "termMonths"),
      ...opt("date", "promotionalAprEndDate", "startDate", "endDate"),
      ["annualFeeRenewalDateMillis", "annual_fee_renewal_date", "date", true],
      ["statementBalanceAsOfMillis", "statement_balance_as_of_utc", "instant", true],
      ["simplefinBalanceAsOf", "simplefin_balance_as_of_utc", "instant", true],
      ...need("money", "currentBalance", "creditLimit", "originalPrincipal", "annualFeeAmount", "homePrice", "annualPropertyTax"),
      ...need("money", "annualHomeInsurance", "monthlyHoa", "monthlyPmi", "extraMonthlyPrincipal"),
      ...opt("money", "statementAmountDue", "monthlyPaymentAmount", "simplefinBalance"),
      ["linkedBillId", "payment_bill_id", ref("bill"), true],
      ["annualFeeLinkedBillId", "annual_fee_bill_id", ref("bill"), true],
      ["linkedPropertyTaxBillId", "property_tax_bill_id", ref("bill"), true],
      ["linkedHomeInsuranceBillId", "home_insurance_bill_id", ref("bill"), true],
      ["linkedHoaBillId", "hoa_bill_id", ref("bill"), true],
      ["linkedPmiBillId", "pmi_bill_id", ref("bill"), true],
    ],
  },
  bank_account: {
    plural: "bank-accounts",
    cols: [
      ...need("text", "name"),
      ["type", "account_type", "plain"],
      ...opt("money", "balance", "availableBalance"),
      ["balanceAsOf", "balance_as_of_utc", "instant", true],
      ...opt("text", "simplefinAccountKey"),
    ],
  },
  btc_wallet: { plural: "btc-wallets", cols: [...need("text", "name"), ...need("plain", "sats", "retirement"), ...opt("text", "notes"),
      // The server's to set. `need`, so an empty one is never sent.
      ...need("text", "nomoxcelRef"), ["nomoxcelAsOf", "nomoxcel_as_of_utc", "instant"]] },
  cash_holding: { plural: "cash-holdings", cols: [...need("text", "name"), ...need("money", "amount"), ...opt("text", "notes")] },
  goal: {
    plural: "goals",
    cols: [
      ...need("text", "name", "color"),
      ...need("plain", "category"),
      ...need("money", "targetAmount", "currentAmount", "monthlyContribution"),
      ...opt("date", "targetDate"),
      ...opt("text", "notes"),
    ],
  },
  monthly_budget: { plural: "monthly-budgets", cols: need("text", "periodMonth") },
  paycheck_settings: {
    plural: "paycheck-settings",
    cols: [
      ...need("text", "name"),
      ...need("plain", "payType", "standardHoursPerPeriod", "overtimeHours", "overtimeMultiplier", "payFrequency", "filingStatus", "allowances", "taxOverrides"),
      ...need("money", "hourlyRate", "annualSalary"),
      ...opt("text", "state", "county"),
      ...need("list", "preTaxDeductions", "postTaxDeductions", "closedYears"),
      ...need("places", "directDeposits"),
      ["firstPaydayOfYearMillis", "first_payday_of_year", "date", true],
    ],
  },
  pay_change: {
    plural: "pay-changes",
    cols: [...need("date", "effectiveDate"), ...opt("plain", "payType", "standardHoursPerPeriod"), ...opt("money", "hourlyRate", "annualSalary"), ...opt("text", "note")],
  },
  paycheck: {
    plural: "paychecks",
    cols: [
      ...need("date", "payDate"),
      ...need("money", "grossPay", "netPay"),
      ...opt("money", "totalTaxes", "totalPreTaxDeductions", "totalPostTaxDeductions"),
      ...opt("plain", "overtimeHours"),
      ...opt("text", "notes"),
      ...need("list", "earnings", "taxes", "preTaxDeductions", "postTaxDeductions", "employerContributions"),
      ...need("places", "deposits"),
      ...need("plain", "autoGenerated", "bonus"),
    ],
  },
};

/** Dollars as the server keeps them. Rounds half away from zero on the decimal digits, not the float. */
export function toMoney(v: unknown): string | null {
  const n = typeof v === "number" ? v : v == null || v === "" ? NaN : Number(v);
  if (!Number.isFinite(n)) return null;
  // Very small and very large numbers print with an exponent already; neither has cents worth keeping.
  const cents = Math.abs(n) < 0.001 ? 0 : Math.round(Number(`${Math.abs(n)}e2`));
  if (!Number.isSafeInteger(cents)) return null;
  const s = `${Math.floor(cents / 100)}.${String(cents % 100).padStart(2, "0")}`;
  return n < 0 && cents > 0 ? `-${s}` : s;
}

/** The calendar day a moment falls on here, as YYYY-MM-DD. The screens use 0 for "not set". */
export function toDate(v: unknown): string | null {
  if (typeof v !== "number" || !Number.isFinite(v) || v === 0) return null;
  const d = new Date(v);
  const p = (n: number, w = 2) => String(n).padStart(w, "0");
  return Number.isNaN(d.getTime()) ? null : `${p(d.getFullYear(), 4)}-${p(d.getMonth() + 1)}-${p(d.getDate())}`;
}

/** Midnight here on that day. Built from its parts, so a clock change that day doesn't move it. */
export function fromDate(v: unknown): number | null {
  const m = typeof v === "string" ? /^(\d{4})-(\d{2})-(\d{2})$/.exec(v) : null;
  return m ? new Date(Number(m[1]), Number(m[2]) - 1, Number(m[3])).getTime() : null;
}

function toInstant(v: unknown): string | null {
  if (typeof v !== "number" || !Number.isFinite(v) || v === 0) return null;
  const d = new Date(v);
  return Number.isNaN(d.getTime()) ? null : d.toISOString();
}

export type Ids = {
  /** The id the screens use for a server row. */
  shown: (serverId: string) => string;
  /** The server's id for one the screens use, or undefined while that record isn't saved yet. */
  stored: (id: string) => string | undefined;
};

/** An account that isn't saved yet is left out: the name beside it still says where the money went. */
function accountIds(list: unknown, id: (id: string) => string | undefined): unknown {
  if (!Array.isArray(list)) return list;
  return list.map((d: Json) => (typeof d?.accountId === "string" ? { ...d, accountId: id(d.accountId) } : d));
}

/** A server row as the screens' record, without its children. */
export function toScreen(type: string, row: Row, ids: Ids): Json {
  const out: Json = { id: ids.shown(row.id), createdAt: Date.parse(row.created_utc) || 0, updatedAt: Date.parse(row.updated_utc) || 0 };
  for (const [key, col, kind] of TYPES[type]!.cols) {
    const v = row[col];
    if (v == null) out[key] = null;
    else if (kind === "money") out[key] = Number(v);
    else if (kind === "date") out[key] = fromDate(v);
    else if (kind === "instant") out[key] = Date.parse(String(v));
    // A masked reference (`{"private": true}`) has no id to show.
    else if (kind === "places") out[key] = accountIds(v, ids.shown);
    else if (typeof kind === "object") out[key] = typeof v === "string" ? ids.shown(v) : null;
    else out[key] = v;
  }
  return out;
}

export type Pending = { col: string; id: string };

/**
 * The columns for a screen's record. Only what has a value the server takes: an empty required
 * field is left out, so the server keeps what it has. `pending` lists links to records that aren't
 * saved yet.
 */
export function toColumns(type: string, rec: Json, ids: Ids): { cols: Json; pending: Pending[] } {
  const cols: Json = {};
  const pending: Pending[] = [];
  for (const [key, col, kind, empty] of TYPES[type]!.cols) {
    let v: unknown = rec[key] ?? null;
    if (v !== null) {
      if (kind === "money") v = toMoney(v);
      else if (kind === "date") v = toDate(v);
      else if (kind === "instant") v = toInstant(v);
      else if (kind === "text" && empty) v = String(v) === "" ? null : v;
      else if (kind === "places") v = accountIds(v, ids.stored);
      else if (typeof kind === "object") {
        const id = String(v);
        v = id ? (ids.stored(id) ?? null) : null;
        if (id && v === null) pending.push({ col, id });
      }
    }
    if (v === null && (kind === "list" || kind === "places")) v = [];
    if (v !== null || empty) cols[col] = v;
  }
  return { cols, pending };
}

/** JSON that doesn't depend on the order of keys. */
export function same(a: unknown, b: unknown): boolean {
  const norm = (v: unknown): unknown =>
    Array.isArray(v)
      ? v.map(norm)
      : v && typeof v === "object"
        ? Object.fromEntries(
            Object.entries(v as Json)
              .filter(([, x]) => x !== undefined)
              .sort(([x], [y]) => (x < y ? -1 : 1))
              .map(([k, x]) => [k, norm(x)]),
          )
        : v;
  return JSON.stringify(norm(a)) === JSON.stringify(norm(b));
}

/** What changed between two sets of columns. */
export function changes(before: Json, after: Json): Json {
  return Object.fromEntries(Object.entries(after).filter(([k, v]) => !same(before[k] ?? null, v)));
}
