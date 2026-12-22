import { describe, expect, it } from "vitest";
import { paydaysInYear, retirementPercent, tryPay } from "../src/lib/payModel";
import { calculatePaycheck, defaultSalaryConfig, type Deduction, type SalaryConfig } from "../src/lib/salary";

const NOW = new Date(2026, 11, 21, 12).getTime();
const cut = (over: Partial<Deduction>): Deduction => ({ id: "k", name: "401k", amount: 6, isPercentage: true, isEnabled: true, ...over });
const pay = (over: Partial<SalaryConfig> = {}): SalaryConfig => ({ ...defaultSalaryConfig(), hourlyRate: 50, state: "PA", overtimeMultiplier: 1.5, firstPaydayOfYearMillis: new Date(2026, 0, 2).getTime(), ...over });

describe("trying a paycheck", () => {
  it("is today's paycheck with nothing changed", () => {
    const c = pay({ preTaxDeductions: [cut({})] });
    expect(tryPay(c, {}, NOW)).toEqual(calculatePaycheck(c, NOW));
  });
  it("uses the rate being tried over raises on record", () => {
    const c = pay({ payRateHistory: [{ id: "r", effectiveDate: new Date(2026, 5, 1).getTime(), payType: "HOURLY", hourlyRate: 52 }] });
    expect(tryPay(c, {}, NOW).grossPay).toBe(52 * 80);
    expect(tryPay(c, { rate: 60 }, NOW).grossPay).toBe(60 * 80);
  });
  it("tries a salary and overtime", () => {
    expect(tryPay(pay({ payType: "SALARY", annualSalary: 52_000 }), { rate: 78_000 }, NOW).grossPay).toBeCloseTo(3000);
    expect(tryPay(pay(), { overtime: 4 }, NOW).overtimePay).toBe(300);
  });
  it("moves a 401(k), whether it is a percent, an amount or not there yet", () => {
    for (const list of [[cut({})], [cut({ amount: 240, isPercentage: false })], []]) {
      const c = pay({ preTaxDeductions: list });
      expect(retirementPercent(c, 4000)).toBe(list.length ? 6 : 0);
      expect(tryPay(c, { retirement: 10 }, NOW).totalPreTaxDeductions).toBeCloseTo(400);
    }
  });
  it("keeps the split between a regular and a Roth 401(k)", () => {
    const c = pay({ preTaxDeductions: [cut({ amount: 6 })], postTaxDeductions: [cut({ id: "r", name: "Roth 401k", amount: 2 })] });
    const tried = tryPay(c, { retirement: 16 }, NOW);
    expect([tried.totalPreTaxDeductions, tried.totalPostTaxDeductions].map(Math.round)).toEqual([480, 160]);
  });
  it("ignores a 401(k) that is switched off", () => {
    expect(retirementPercent(pay({ preTaxDeductions: [cut({ isEnabled: false })] }), 4000)).toBe(0);
  });
});

describe("paydays", () => {
  it("finds next year's, and the months with three", () => {
    const { days, extraMonths } = paydaysInYear(pay(), 2027, NOW);
    expect(days).toHaveLength(27);
    expect(extraMonths).toEqual([0, 6, 11]);
  });
  it("has none without a first payday", () => {
    expect(paydaysInYear(pay({ firstPaydayOfYearMillis: null }), 2027, NOW).days).toEqual([]);
  });
});
