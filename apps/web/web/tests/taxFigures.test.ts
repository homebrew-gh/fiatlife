/** Tax figures kept on the server: worked out from, proposed, used and corrected, against a real server. */
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { calculatePaycheck, defaultSalaryConfig } from "../src/lib/salary";
import * as session from "../src/lib/server/session";
import { calculateFederalTax, estimateStateTaxRate, federalStandardDeduction, setSavedFigures, socialSecurityWageBase, taxTableYear, type FilingStatus, type TaxFigures } from "../src/lib/tax";
import { compareFigures, discardTaxFigures, loadTaxFigures, saveTaxFigures, stateRateFor, withProposal } from "../src/lib/taxFigures";
import { PASSWORD, startServer, type Sender, type TestServer } from "./server";

const by = <T>(v: T, joint: T): Record<FilingStatus, T> => ({ SINGLE: v, MARRIED_FILING_JOINTLY: joint, MARRIED_FILING_SEPARATELY: v, HEAD_OF_HOUSEHOLD: v });
const tops = [13_000, 53_000, 112_000, 213_000, 271_000, 677_000];
const next: TaxFigures = { brackets: { rates: [10, 12, 22, 24, 32, 35, 37], upTo: by(tops, tops.map((t) => t * 2)) }, standardDeduction: by(17_000, 34_000), socialSecurityWageBase: 200_000 };

afterEach(() => setSavedFigures([]));

describe("working out taxes", () => {
  it("uses the saved figures for their year and later, and leaves other years alone", () => {
    const before = calculateFederalTax(60_000, "SINGLE", 2027);
    setSavedFigures([{ year: 2028, figures: next }]);
    expect(calculateFederalTax(60_000, "SINGLE", 2027)).toBe(before);
    expect(calculateFederalTax(60_000, "SINGLE", 2028)).toBeCloseTo(1_300 + 4_800 + 0.22 * 7_000);
    expect([taxTableYear(2028), federalStandardDeduction("MARRIED_FILING_JOINTLY", 2030), socialSecurityWageBase(2029)]).toEqual([2028, 34_000, 200_000]);
  });
  it("takes the parts a year doesn't have from the year before, and says so", () => {
    setSavedFigures([{ year: 2028, figures: { standardDeduction: next.standardDeduction } }]);
    expect(federalStandardDeduction("SINGLE", 2028)).toBe(17_000);
    expect(socialSecurityWageBase(2028)).toBe(192_300);
    expect(taxTableYear(2028)).toBe(2027);
  });
  it("puts a new state rate in the paychecks of its year", () => {
    const pay = { ...defaultSalaryConfig(), hourlyRate: 40, state: "PA" };
    const state = (year: number) => calculatePaycheck(pay, new Date(year, 5, 1).getTime()).stateTax;
    const old = state(2027);
    setSavedFigures([{ year: 2027, figures: { stateRates: { PA: 6.14 } } }, { year: 2025, figures: { stateRates: { NC: 4.25 } } }]);
    expect(state(2027)).toBeCloseTo(old * 2);
    expect(state(2026)).toBeCloseTo(old);
    expect([2025, 2026].map((y) => estimateStateTaxRate("NC", y))).toEqual([0.0425, 0.0399]);
    expect([stateRateFor("PA", 2028), stateRateFor("PA", 2027), stateRateFor("PA", 2026)]).toEqual([null, 6.14, 3.07]);
  });
});

it("points out figures that move more than they usually do", () => {
  const lines = compareFigures(2028, next);
  const odd = (s: FilingStatus) => lines.filter((l) => l.status === s && l.odd).map((l) => l.label);
  expect(odd("SINGLE")).toEqual([]);
  // Its top bracket ends at half the joint one's, which these made-up figures get wrong.
  expect(odd("MARRIED_FILING_SEPARATELY")).toEqual(["35% bracket ends"]);
  const slip = { ...next, socialSecurityWageBase: 1_920_000, stateRates: { PA: 0.0307 } };
  expect(compareFigures(2028, slip).filter((l) => l.status == null).map((l) => [l.label, l.was, l.odd])).toEqual([["Social Security wage limit", 192_300, true], ["PA income tax", 3.07, true]]);
});

describe("on the server", () => {
  let server: TestServer;
  let sam: Sender;
  beforeEach(async () => {
    server = await startServer({ golden: false });
    vi.stubGlobal("fetch", server.browser());
    vi.stubGlobal("location", { origin: server.url });
    await session.signInWithPassword("sam", PASSWORD);
    session.openHousehold("home");
    sam = await server.signIn();
  });
  afterEach(() => {
    vi.unstubAllGlobals();
    server.stop();
  });
  const propose = (json: object) => sam("/households/home/tax-figure-drafts", { json: { sources: [{ title: "Made up", url: "https://example.gov/a" }], ...json } });

  it("counts a proposal only once it is used, on top of what is there", async () => {
    await saveTaxFigures(undefined, { year: 2028, figures: { stateRates: { PA: 3.5, NJ: 5 } }, sources: [{ title: null, url: "https://example.gov/b" }] });
    await propose({ year: 2028, social_security_wage_base: 200_000, state_rates: { PA: 3 } });
    let now = await loadTaxFigures();
    expect(socialSecurityWageBase(2028)).toBe(192_300);
    const [p] = now.waiting;
    await saveTaxFigures(now.years[0], withProposal(now.years[0], p!), p!.id);
    now = await loadTaxFigures();
    expect(now.waiting).toEqual([]);
    expect(now.years).toMatchObject([{ year: 2028, version: 2, figures: { socialSecurityWageBase: 200_000, stateRates: { PA: 3, NJ: 5 } }, sources: [{ url: "https://example.gov/a" }, { url: "https://example.gov/b" }] }]);
    expect([socialSecurityWageBase(2028), estimateStateTaxRate("PA", 2028)]).toEqual([200_000, 0.03]);
  });

  it("keeps nothing that is already built in, and goes back to it", async () => {
    await propose({ year: 2027, social_security_wage_base: "192300.00" });
    let now = await loadTaxFigures();
    await saveTaxFigures(undefined, withProposal(undefined, now.waiting[0]!), now.waiting[0]!.id);
    expect(await loadTaxFigures()).toEqual({ years: [], waiting: [] });
    await saveTaxFigures(undefined, { year: 2028, figures: next, sources: [] });
    now = await loadTaxFigures();
    expect(now.years[0]!.figures).toEqual(next);
    await saveTaxFigures(now.years[0], { year: 2028, figures: {}, sources: [] });
    await loadTaxFigures();
    expect(taxTableYear(2028)).toBe(2027);
    await propose({ year: 2028, social_security_wage_base: 1 });
    await discardTaxFigures((await loadTaxFigures()).waiting[0]!.id);
    expect((await loadTaxFigures()).waiting).toEqual([]);
  });
});
