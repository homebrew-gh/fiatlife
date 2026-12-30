import { describe, expect, it } from "vitest";
import { sameDay } from "../src/lib/paycheckDrafts";
import {
  applyInferredPayRatesForAllLogYears, calculateAnnual, calculatePaycheck, computeMonthlyTakeHome, defaultSalaryConfig, inferPayRatesFromLogs, isBonusCheck, missingPaydaysForYear,
  resolvePaydayAnchor, summarizeYtd, type PaycheckLogEntry, type SalaryConfig,
} from "../src/lib/salary";

// Android's BonusCheckTest has the same cases.
const day = (y: number, m: number, d: number) => new Date(y, m - 1, d).getTime();
const JAN_9 = day(2026, 1, 9);
const paydays = (n: number) => Array.from({ length: n }, (_, i) => day(2026, 1, 9 + i * 14));

/** $3,000, 10% federal tax. */
const check = (payDate: number, gross = 3000): PaycheckLogEntry => ({
  id: `c${payDate}`, payDate, grossPay: gross, netPay: gross * 0.9, totalTaxes: gross * 0.1, overtimeHours: 4,
  earnings: [{ id: "r", label: "Regular", amount: gross, hours: 80 }], taxes: [{ id: "f", label: "Federal income tax", amount: gross * 0.1 }],
});
/** $10,000, 22% federal tax. */
const bonus = (payDate: number, label = "Bonus", marked?: boolean): PaycheckLogEntry => ({
  id: `b${payDate}`, payDate, grossPay: 10_000, netPay: 7_800, totalTaxes: 2_200, ...(marked ? { bonus: true } : {}),
  earnings: [{ id: "b", label, amount: 10_000 }], taxes: [{ id: "f", label: "Federal income tax", amount: 2_200 }],
});
const pay = (...log: PaycheckLogEntry[]): SalaryConfig =>
  applyInferredPayRatesForAllLogYears({ ...defaultSalaryConfig(), hourlyRate: 37.5, firstPaydayOfYearMillis: JAN_9, paycheckLog: log });
const year = (c: SalaryConfig, asOf: number) => summarizeYtd(c, calculatePaycheck(c, asOf), calculateAnnual(c, 0, 2026), 2026, asOf);

describe("a bonus check", () => {
  const ten = paydays(10).map((d) => check(d));
  const asOf = day(2026, 5, 20);

  it("is one that is marked, or that pays only a bonus", () => {
    expect(isBonusCheck(bonus(asOf))).toBe(true);
    expect(isBonusCheck(bonus(asOf, "Annual bonus"))).toBe(true);
    expect(isBonusCheck(bonus(asOf, "Award"))).toBe(false);
    expect(isBonusCheck(bonus(asOf, "Award", true))).toBe(true);
    expect(isBonusCheck(check(asOf))).toBe(false);
    const withOne = check(asOf);
    expect(isBonusCheck({ ...withOne, earnings: [...withOne.earnings!, { id: "b", label: "Bonus", amount: 500 }] })).toBe(false);
    expect(isBonusCheck({})).toBe(false);
  });

  it("is not a raise, in its own year or the next", () => {
    const c = pay(...ten, bonus(day(2026, 5, 18), "Award", true));
    expect(inferPayRatesFromLogs(c, 2026).raises).toEqual([]);
    expect(calculatePaycheck(c, asOf).grossPay).toBeCloseTo(3000);
    expect(inferPayRatesFromLogs(pay(...c.paycheckLog!, check(day(2027, 1, 8), 3200)), 2027).raises).toMatchObject([{ previousRegularGross: 3000, newRegularGross: 3200 }]);
  });

  it("is not the starting pay when it is the year's first check", () => {
    const c = pay(bonus(day(2026, 1, 5)), ...ten);
    expect(inferPayRatesFromLogs(c, 2026).startingRate).toMatchObject({ effectiveDate: JAN_9, regularGrossPerPaycheck: 3000 });
  });

  it("adds what it paid to the year and changes nothing else about it", () => {
    const [without, withIt] = [year(pay(...ten), asOf), year(pay(...ten, bonus(day(2026, 5, 18))), asOf)];
    expect(withIt.grossPay).toBeCloseTo(without.grossPay + 10_000);
    expect(withIt.totalTaxes).toBeCloseTo(without.totalTaxes + 2_200);
    const [a, b] = [without.annualExtrapolation, withIt.annualExtrapolation];
    expect(b.annualGrossPay).toBeCloseTo(a.annualGrossPay + 10_000);
    expect(b.annualNetPay).toBeCloseTo(a.annualNetPay + 7_800);
    expect(b.annualTotalTaxes).toBeCloseTo(a.annualTotalTaxes + 2_200);
    expect(b.averageOvertimeHoursPerPaycheck).toBeCloseTo(4);
    expect([b.basedOnPaychecks, b.remainingPaychecksProjected]).toEqual([10, a.remainingPaychecksProjected]);
    expect(b.perPaycheckNet).toBeCloseTo(a.perPaycheckNet);
    expect(withIt.netVariance).toBeCloseTo(without.netVariance);
    expect([withIt.paycheckCount, withIt.remainingPaychecks]).toEqual([10, without.remainingPaychecks]);
  });

  it("leaves its payday to the paycheck, and doesn't move the paydays", () => {
    const [last, ...before] = [...ten].reverse();
    const c = pay(...before, bonus(last!.payDate));
    expect(missingPaydaysForYear(c, 2026, asOf)).toEqual([last!.payDate]);
    const only = pay(bonus(day(2026, 5, 18)));
    expect(resolvePaydayAnchor(only, 2026, asOf)).toBe(JAN_9);
    expect(missingPaydaysForYear(only, 2026, asOf)).toHaveLength(10);
  });

  it("comes on top of the month's paychecks", () => {
    const [without, withIt] = [pay(...ten), pay(...ten, bonus(day(2026, 5, 29), "Award", true))].map((c) => computeMonthlyTakeHome(c, asOf, asOf));
    expect(withIt!.totalTakeHome).toBeCloseTo(without!.totalTakeHome + 7_800);
    expect(withIt!.remainingPaycheckCount).toBe(without!.remainingPaycheckCount);
    expect(withIt!.loggedBonusTotal).toBeCloseTo(10_000);
  });

  it("logged before any paycheck keeps the year's estimate", () => {
    const early = day(2026, 1, 6);
    const [none, one] = [year(pay(), early), year(pay(bonus(day(2026, 1, 5))), early)].map((y) => y.annualExtrapolation);
    expect(one!.annualGrossPay).toBeCloseTo(none!.annualGrossPay + 10_000);
    expect(one!.perPaycheckGross).toBeCloseTo(3000);
  });

  it("neither replaces nor doubles the paycheck of the same day", () => {
    const [estimate, real] = [{ ...check(JAN_9), id: "e", autoGenerated: true }, bonus(JAN_9)];
    expect(sameDay([estimate, real], check(JAN_9))).toEqual({ estimates: [estimate], logged: [] });
    expect(sameDay([estimate, real], bonus(JAN_9, "Award", true))).toEqual({ estimates: [], logged: [real] });
  });
});
