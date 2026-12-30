import { describe, expect, it } from "vitest";
import { applyInferredPayRatesForAllLogYears, calculateAnnual, calculatePaycheck, defaultSalaryConfig, inferPayRatesFromLogs, summarizeYtd, type PaycheckLogEntry, type SalaryConfig } from "../src/lib/salary";
import { calculateFederalTax, federalStandardDeduction, socialSecurityWageBase, taxTableYear } from "../src/lib/tax";

// Android's PaycheckTaxTest has the same cases.
const day = (y: number, m: number, d: number) => new Date(y, m - 1, d).getTime();
const FIRST = day(2027, 1, 8);
const check = (payDate: number, grossPay: number): PaycheckLogEntry => ({ id: `c${payDate}`, payDate, grossPay, netPay: grossPay * 0.75, totalTaxes: grossPay * 0.2, earnings: [{ id: "e", label: "Regular", amount: grossPay, hours: 80 }] });

/** 2026 at $3,000 a paycheck, $3,200 from July. Paydays run on into 2027. */
function raisedIn2026(...later: PaycheckLogEntry[]): SalaryConfig {
  const logs = Array.from({ length: 26 }, (_, i) => day(2026, 1, 9 + i * 14)).map((d) => check(d, d < day(2026, 7, 1) ? 3000 : 3200));
  return applyInferredPayRatesForAllLogYears({ ...defaultSalaryConfig(), hourlyRate: 37.5, firstPaydayOfYearMillis: day(2026, 1, 9), paycheckLog: [...logs, ...later] });
}
const yearEndGross = (c: SalaryConfig, asOf: number) => summarizeYtd(c, calculatePaycheck(c, asOf), calculateAnnual(c, 0, 2027), 2027, asOf).annualExtrapolation.annualGrossPay;

describe("2027", () => {
  it("has its own tax figures", () => {
    expect(taxTableYear(2027)).toBe(2027);
    expect(calculateFederalTax(100_000, "SINGLE", 2027)).toBeCloseTo(1_280 + 4_707 + 0.22 * (100_000 - 52_025));
    expect(calculateFederalTax(100_000, "HEAD_OF_HOUSEHOLD", 2027)).toBeCloseTo(1_825 + 6_168 + 0.22 * (100_000 - 69_650));
    expect(federalStandardDeduction("MARRIED_FILING_JOINTLY", 2027)).toBe(33_200);
    expect(socialSecurityWageBase(2027)).toBe(192_300);
  });
  it("counts a raise on a year's first paycheck", () => {
    const c = raisedIn2026(check(FIRST, 3400));
    expect(calculatePaycheck(c, FIRST).grossPay).toBeCloseTo(3400);
    expect(yearEndGross(c, FIRST)).toBeCloseTo(26 * 3400);
    expect(inferPayRatesFromLogs(c, 2027).raises).toHaveLength(1);
  });
  it("finds no raise when January's pay is December's", () => {
    const c = raisedIn2026(check(FIRST, 3200));
    expect(inferPayRatesFromLogs(c, 2027).raises).toHaveLength(0);
    expect(yearEndGross(c, FIRST)).toBeCloseTo(26 * 3200);
  });
  it("counts a raise entered ahead from its day", () => {
    const c = raisedIn2026(check(FIRST, 3200));
    c.payRateHistory = [...(c.payRateHistory ?? []), { id: "march", effectiveDate: day(2027, 3, 5), payType: "HOURLY", hourlyRate: 42.5 }];
    expect(calculatePaycheck(c, FIRST).grossPay).toBeCloseTo(3200);
    expect(yearEndGross(c, FIRST)).toBeCloseTo(4 * 3200 + 22 * 3400);
  });
});
