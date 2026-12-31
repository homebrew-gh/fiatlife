import { describe, expect, it } from "vitest";
import { overtimeTaxBack, paydaysInYear, retirementPercent, tryPay } from "../src/lib/payModel";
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
      expect(retirementPercent(c.preTaxDeductions, 4000)).toBe(list.length ? 6 : 0);
      expect(tryPay(c, { preTax401k: 10 }, NOW).totalPreTaxDeductions).toBeCloseTo(400);
    }
  });
  it("moves a regular and a Roth 401(k) apart, each taxed its own way", () => {
    const c = pay({ preTaxDeductions: [cut({ amount: 6 })], postTaxDeductions: [cut({ id: "r", name: "Roth 401k", amount: 2 })] });
    const today = tryPay(c, {}, NOW);
    const regular = tryPay(c, { preTax401k: 10 }, NOW);
    expect([regular.totalPreTaxDeductions, regular.totalPostTaxDeductions].map(Math.round)).toEqual([400, 80]);
    // $160 more, less 22% federal. Pennsylvania taxes it all the same.
    expect(today.netPay - regular.netPay).toBeCloseTo(160 * 0.78);
    expect(regular.stateTax).toBeCloseTo(4000 * 0.0307);
    const roth = tryPay(c, { afterTax401k: 6 }, NOW);
    expect(today.netPay - roth.netPay).toBeCloseTo(160);
  });
  it("takes a pre-tax 401(k) off state wages outside Pennsylvania", () => {
    expect(tryPay(pay({ state: "IA", preTaxDeductions: [cut({})] }), {}, NOW).stateTax).toBeCloseTo(3760 * 0.038);
  });
  it("leaves a 401(k) loan being paid back alone", () => {
    const c = pay({ postTaxDeductions: [cut({ name: "401k loan", amount: 100, isPercentage: false })] });
    expect(retirementPercent(c.postTaxDeductions, 4000)).toBe(0);
    expect(tryPay(c, { afterTax401k: 5 }, NOW).totalPostTaxDeductions).toBeCloseTo(300);
  });
  it("taxes only the usual pay at a federal rate typed from a paystub", () => {
    const own = pay();
    const typed = pay({ taxOverrides: { customFederalTaxRate: 0.1 } });
    expect(tryPay(typed, {}, NOW).federalTax).toBeCloseTo(400);
    for (const trial of [{ overtime: 10 }, { rate: 55 }, { preTax401k: 10 }]) {
      const change = (c: SalaryConfig) => tryPay(c, trial, NOW).federalTax - tryPay(c, {}, NOW).federalTax;
      expect(change(typed)).toBeCloseTo(change(own));
    }
    expect(tryPay(typed, { overtime: 4 }, NOW).federalTax).toBeCloseTo(400 + 300 * 0.22);
    expect(tryPay(pay({ taxOverrides: { customFederalTaxRate: 0 } }), { overtime: 10 }, NOW).federalTax).toBe(0);
  });
  it("finds what the overtime deduction gives back over a year", () => {
    const back = (over: Partial<SalaryConfig>) => { const c = pay(over); return overtimeTaxBack(c, tryPay(c, { overtime: 4 }, NOW), NOW); };
    expect(back({})).toBeCloseTo(100 * 26 * 0.22);
    // Double time: still only the half on top.
    expect(back({ overtimeMultiplier: 2 })).toBeCloseTo(100 * 26 * 0.22);
    expect(back({ overtimeMultiplier: 1 })).toBe(0);
    expect(back({ filingStatus: "MARRIED_FILING_SEPARATELY" })).toBe(0);
  });
  it("ignores a 401(k) that is switched off", () => {
    expect(retirementPercent([cut({ isEnabled: false })], 4000)).toBe(0);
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
