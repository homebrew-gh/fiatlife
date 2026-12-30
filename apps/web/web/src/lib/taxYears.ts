/** The end of a year of paychecks: its W-2s, its finished tax return, and closing it (SCHEMA §2.23). */
import { classifyTaxLine, entryPreTax, entryTaxes, logsForYear, type PaycheckLogEntry, type SalaryConfig, type TaxLineKind } from "./salary";
import { send, sendForBlob } from "./server/http";
import { householdPath } from "./server/session";
import type { FilingStatus } from "./tax";

export type W2 = { employer: string; wages: number; federalWithheld: number; socialSecurity: number; medicare: number; stateWithheld: number };
export type FinishedReturn = {
  filingStatus: FilingStatus;
  agi: number;
  taxableIncome: number;
  totalTax: number;
  federalWithheld: number;
  /** Below zero when tax was owed. */
  refund: number;
};
export type TaxFileRole = "w2" | "tax_return" | "state_return";
export type TaxFile = { id?: string; role: TaxFileRole; sha256: string; name: string };
export type TaxYear = {
  owner: string;
  year: number;
  /** Seen by the rest of the household. */
  shared: boolean;
  w2s: W2[];
  finished: FinishedReturn | null;
  files: TaxFile[];
  /** 0 until it is saved. */
  version: number;
};

type Money<T> = { [K in keyof T]: string };
type Row = {
  owner_user_id: string;
  year: number;
  shared: boolean;
  w2s: (Money<{ wages: 0; federal_withheld: 0; social_security: 0; medicare: 0; state_withheld: 0 }> & { employer: string | null })[];
  return: (Money<{ agi: 0; taxable_income: 0; total_tax: 0; federal_withheld: 0; refund: 0 }> & { filing_status: FilingStatus }) | null;
  files: { id: string; role: TaxFileRole; sha256: string; name: string | null }[];
  version: number;
};

export const emptyTaxYear = (year: number): TaxYear => ({ owner: "", year, shared: false, w2s: [], finished: null, files: [], version: 0 });

const read = (r: Row): TaxYear => ({
  owner: r.owner_user_id,
  year: r.year,
  shared: r.shared,
  w2s: r.w2s.map((w) => ({
    employer: w.employer ?? "",
    wages: Number(w.wages),
    federalWithheld: Number(w.federal_withheld),
    socialSecurity: Number(w.social_security),
    medicare: Number(w.medicare),
    stateWithheld: Number(w.state_withheld),
  })),
  finished: r.return && {
    filingStatus: r.return.filing_status,
    agi: Number(r.return.agi),
    taxableIncome: Number(r.return.taxable_income),
    totalTax: Number(r.return.total_tax),
    federalWithheld: Number(r.return.federal_withheld),
    refund: Number(r.return.refund),
  },
  files: r.files.map((f) => ({ ...f, name: f.name ?? "File" })),
  version: r.version,
});

/** The caller's years, and the ones shared with them. */
export const listTaxYears = async () => (await send<{ tax_years: Row[] }>(householdPath("/tax-years"))).tax_years.map(read);

/** Save the caller's own year whole. Refused when it was changed somewhere else since it was read. */
export async function saveTaxYear(y: TaxYear): Promise<TaxYear> {
  const usd = (n: number) => n.toFixed(2);
  return read(
    await send<Row>(householdPath(`/tax-years/${y.year}`), {
      method: "PUT",
      json: {
        shared: y.shared,
        w2s: y.w2s.map((w) => ({
          employer: w.employer.trim() || null,
          wages: usd(w.wages),
          federal_withheld: usd(w.federalWithheld),
          social_security: usd(w.socialSecurity),
          medicare: usd(w.medicare),
          state_withheld: usd(w.stateWithheld),
        })),
        return: y.finished && {
          filing_status: y.finished.filingStatus,
          agi: usd(y.finished.agi),
          taxable_income: usd(y.finished.taxableIncome),
          total_tax: usd(y.finished.totalTax),
          federal_withheld: usd(y.finished.federalWithheld),
          refund: usd(y.finished.refund),
        },
        files: y.files.map((f) => ({ role: f.role, sha256: f.sha256, name: f.name })),
        expected_version: y.version,
      },
    }),
  );
}

export const taxFile = (f: TaxFile) => sendForBlob(householdPath(`/tax-files/${f.id}`));

/** The return for a person's year: their own, or a joint one someone else in the household added. */
export function returnFor(years: TaxYear[], me: string, year: number): TaxYear | null {
  const of = years.filter((y) => y.year === year && y.finished);
  return of.find((y) => y.owner === me) ?? of.find((y) => y.finished!.filingStatus === "MARRIED_FILING_JOINTLY") ?? null;
}

// ---- Matching W-2s ----

export type W2Line = {
  label: string;
  /** Null when no logged paycheck names it. */
  paychecks: number | null;
  w2: number;
  /** W-2 less paychecks. A dollar either way is rounding. */
  off: number | null;
};

/** What the W-2s say beside what the year's paychecks add up to. */
export function matchW2s(logs: PaycheckLogEntry[], w2s: W2[]): W2Line[] {
  const sum = <T,>(list: T[], n: (x: T) => number) => list.reduce((s, x) => s + n(x), 0);
  const line = (label: string, paychecks: number | null, w2: number): W2Line => {
    const diff = paychecks == null ? 0 : Math.round((w2 - paychecks) * 100) / 100;
    return { label, paychecks, w2, off: paychecks == null || Math.abs(diff) < 1 ? null : diff };
  };
  const taxes = logs.flatMap(entryTaxes);
  const withheld = (kind: TaxLineKind) => {
    const of = taxes.filter((t) => classifyTaxLine(t.label) === kind);
    return of.length > 0 ? sum(of, (t) => t.amount) : null;
  };
  // Box 1 leaves out what was taken before tax.
  const wages = sum(logs, (e) => e.grossPay) - sum(logs.flatMap(entryPreTax), (l) => l.amount);
  return [
    line("Wages (box 1)", wages, sum(w2s, (w) => w.wages)),
    line("Federal tax withheld (box 2)", withheld("federal"), sum(w2s, (w) => w.federalWithheld)),
    line("Social Security tax (box 4)", withheld("socialSecurity"), sum(w2s, (w) => w.socialSecurity)),
    line("Medicare tax (box 6)", withheld("medicare"), sum(w2s, (w) => w.medicare)),
    line("State tax withheld (box 17)", withheld("state"), sum(w2s, (w) => w.stateWithheld)),
  ].filter((l) => l.paychecks || l.w2);
}

// ---- Closing ----

export const isClosed = (config: SalaryConfig, year: number) => (config.closedYears ?? []).some((c) => c.year === year);

export const closeYear = (config: SalaryConfig, year: number): SalaryConfig =>
  isClosed(config, year) ? config : { ...config, closedYears: [...(config.closedYears ?? []), { year }].sort((a, b) => a.year - b.year) };

export const reopenYear = (config: SalaryConfig, year: number): SalaryConfig => ({ ...config, closedYears: (config.closedYears ?? []).filter((c) => c.year !== year) });

/** The closed year a paycheck is in or would move into, which its server refuses. */
export const closedYearOf = (config: SalaryConfig, ...payDates: (number | null | undefined)[]): number | null =>
  payDates.map((d) => (d == null ? null : new Date(d).getFullYear())).find((y) => y != null && isClosed(config, y)) ?? null;

/** Last year, while it has paychecks and is still open. */
export function yearToFinish(config: SalaryConfig, now: number): number | null {
  const year = new Date(now).getFullYear() - 1;
  return logsForYear(config, year).length > 0 && !isClosed(config, year) ? year : null;
}
