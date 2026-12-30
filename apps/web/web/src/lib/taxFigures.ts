/** The figures taxes are worked out from, kept by year on the server (SCHEMA §2.24), and what an agent proposes. */
import { send } from "./server/http";
import type { Json } from "./server/map";
import { householdPath } from "./server/session";
import { STATE_RATES_YEAR, builtInFigures, estimateStateTaxRate, figuresFor, setSavedFigures, taxPart, type FilingStatus, type TaxFigures } from "./tax";

export type FigureSource = { title: string | null; url: string };
export type SavedFigures = { year: number; figures: TaxFigures; sources: FigureSource[]; version: number };
export type ProposedFigures = { id: string; year: number; figures: TaxFigures; sources: FigureSource[]; message: string | null; from: string | null };
export type FiguresOnServer = { years: SavedFigures[]; waiting: ProposedFigures[] };

const STATUSES: FilingStatus[] = ["SINGLE", "MARRIED_FILING_JOINTLY", "MARRIED_FILING_SEPARATELY", "HEAD_OF_HOUSEHOLD"];
const each = <T>(f: (s: FilingStatus) => T) => Object.fromEntries(STATUSES.map((s) => [s, f(s)])) as Record<FilingStatus, T>;

function read(j: Json): TaxFigures {
  const b = j.brackets as { rates: number[]; up_to: Record<FilingStatus, string[]> } | undefined;
  const d = j.standard_deduction as Record<FilingStatus, string> | undefined;
  return {
    ...(b ? { brackets: { rates: b.rates, upTo: each((s) => b.up_to[s].map(Number)) } } : {}),
    ...(d ? { standardDeduction: each((s) => Number(d[s])) } : {}),
    ...(j.social_security_wage_base != null ? { socialSecurityWageBase: Number(j.social_security_wage_base) } : {}),
    ...(j.state_rates ? { stateRates: j.state_rates as Record<string, number> } : {}),
  };
}

const write = (f: TaxFigures): Json => ({
  ...(f.brackets ? { brackets: { rates: f.brackets.rates, up_to: f.brackets.upTo } } : {}),
  ...(f.standardDeduction ? { standard_deduction: f.standardDeduction } : {}),
  ...(f.socialSecurityWageBase != null ? { social_security_wage_base: f.socialSecurityWageBase } : {}),
  ...(f.stateRates && Object.keys(f.stateRates).length ? { state_rates: f.stateRates } : {}),
});

/** Read them, and work out taxes from them from here on. */
export async function loadTaxFigures(): Promise<FiguresOnServer> {
  type Row = { figures: Json; sources: FigureSource[] };
  const a = await send<{ years: (Row & SavedFigures)[]; waiting: (Row & ProposedFigures)[] }>(householdPath("/tax-figures"));
  const years = a.years.map((y) => ({ year: y.year, figures: read(y.figures as Json), sources: y.sources, version: y.version }));
  setSavedFigures(years);
  return { years, waiting: a.waiting.map((w) => ({ id: w.id, year: w.year, figures: read(w.figures as Json), sources: w.sources, message: w.message, from: w.from })) };
}

const same = (a: unknown, b: unknown) => JSON.stringify(a) === JSON.stringify(b);

/** Save a year's figures as the person left them. Parts this version already has the same aren't kept twice. */
export async function saveTaxFigures(have: SavedFigures | undefined, next: { year: number; figures: TaxFigures; sources: FigureSource[] }, draft?: string): Promise<void> {
  const own = builtInFigures(next.year);
  const figures = write(Object.fromEntries(Object.entries(next.figures).filter(([k, v]) => !same(v, own[k as keyof TaxFigures]))));
  const at = householdPath(`/tax-figures/${next.year}`);
  if (Object.keys(figures).length > 0) {
    await send(at, { method: "PUT", json: { figures, sources: next.sources, expected_version: have?.version ?? 0, ...(draft ? { draft_id: draft } : {}) } });
    return;
  }
  if (have) await send(at, { method: "DELETE" });
  if (draft) await discardTaxFigures(draft);
}

export const discardTaxFigures = (id: string) => send<unknown>(householdPath(`/tax-figure-drafts/${id}`), { method: "DELETE" });

/** A proposal on top of what is saved for its year: it replaces the parts it has, and leaves the rest. */
export function withProposal(have: SavedFigures | undefined, p: ProposedFigures): { year: number; figures: TaxFigures; sources: FigureSource[] } {
  const states = { ...have?.figures.stateRates, ...p.figures.stateRates };
  const sources = [...p.sources, ...(have?.sources ?? [])].filter((s, i, l) => l.findIndex((x) => x.url === s.url) === i);
  return { year: p.year, figures: { ...have?.figures, ...p.figures, ...(Object.keys(states).length ? { stateRates: states } : {}) }, sources: sources.slice(0, 20) };
}

export type FigureLine = {
  label: string;
  /** Whose it is; null for a figure that is everyone's. */
  status: FilingStatus | null;
  was: number;
  now: number;
  percent: boolean;
  /** More than these figures usually move in a year. */
  odd: boolean;
};

/** Proposed figures beside those of the year before. Inflation raises them a few percent; a law can do more. */
export function compareFigures(year: number, f: TaxFigures): FigureLine[] {
  const line = (label: string, status: FilingStatus | null, was: number, now: number): FigureLine => ({ label, status, was, now, percent: false, odd: now < was || now > was * 1.1 });
  const out: FigureLine[] = [];
  const before = taxPart("brackets", year - 1).value;
  if (f.brackets) {
    f.brackets.rates.forEach((r, i) => {
      if (r !== before.rates[i]) out.push({ label: `Rate of bracket ${i + 1}`, status: null, was: before.rates[i] ?? 0, now: r, percent: true, odd: true });
    });
    if (f.brackets.rates.length < before.rates.length) out.push({ label: "Number of brackets", status: null, was: before.rates.length, now: f.brackets.rates.length, percent: false, odd: true });
  }
  for (const s of STATUSES) {
    f.brackets?.upTo[s].forEach((top, i) => out.push(line(`${f.brackets!.rates[i]}% bracket ends`, s, before.upTo[s][i] ?? 0, top)));
    if (f.standardDeduction) out.push(line("Standard deduction", s, taxPart("standardDeduction", year - 1).value[s], f.standardDeduction[s]));
  }
  if (f.socialSecurityWageBase != null) out.push(line("Social Security wage limit", null, taxPart("socialSecurityWageBase", year - 1).value, f.socialSecurityWageBase));
  for (const [state, now] of Object.entries(f.stateRates ?? {})) {
    const was = Math.round(estimateStateTaxRate(state, year - 1) * 1e6) / 1e4;
    out.push({ label: `${state} income tax`, status: null, was, now, percent: true, odd: Math.abs(now - was) > 1 });
  }
  return out;
}

/** The state rate for a year when it is known, not carried over: saved for it, or built in. */
export function stateRateFor(state: string, year: number): number | null {
  const own = figuresFor(year).stateRates?.[state.toUpperCase()];
  if (own != null) return own;
  return year === STATE_RATES_YEAR && state ? Math.round(estimateStateTaxRate(state, year) * 1e6) / 1e4 : null;
}
