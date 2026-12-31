/** Trying out a different paycheck, and which months bring an extra one. */
import {
  calculatePaycheck,
  effectiveRateAt,
  enumeratePaydays,
  isRetirementDeduction,
  PERIODS_PER_YEAR,
  resolvePaydayAnchor,
  type Deduction,
  type PaycheckCalculation,
  type SalaryConfig,
} from "./salary";
import { calculateFederalTax, federalStandardDeduction, overtimeDeduction } from "./tax";

/** What is being tried; anything left out stays as it is. */
export type PayTrial = { rate?: number; overtime?: number; /** Percent of gross into a 401(k), before tax and after it. */ preTax401k?: number; afterTax401k?: number };

const isOn = (d: Deduction) => d.isEnabled && isRetirementDeduction(d);

/** What goes to a 401(k) now, as a percent of `gross`. Which list it is in says how it is taxed. */
export function retirementPercent(deductions: Deduction[], gross: number): number {
  return deductions.filter(isOn).reduce((sum, d) => sum + (d.isPercentage ? d.amount : gross > 0 ? (d.amount / gross) * 100 : 0), 0);
}

function withRetirement(deductions: Deduction[], gross: number, percent: number, added: Pick<Deduction, "name" | "category">): Deduction[] {
  const was = retirementPercent(deductions, gross);
  if (was <= 0) return [...deductions, { id: "trial", ...added, amount: percent, isPercentage: true, isEnabled: true }];
  return deductions.map((d) => (isOn(d) ? { ...d, isPercentage: true, amount: ((d.isPercentage ? d.amount : (d.amount / gross) * 100) / was) * percent } : d));
}

export function trialConfig(config: SalaryConfig, trial: PayTrial, now = Date.now()): SalaryConfig {
  const next: SalaryConfig = { ...config, overtimeHours: trial.overtime ?? config.overtimeHours };
  if (trial.rate != null) {
    const rate = effectiveRateAt(config, now);
    Object.assign(next, rate, rate.payType === "SALARY" ? { annualSalary: trial.rate } : { hourlyRate: trial.rate });
    // The raises on record would win over the rate being tried.
    next.payRateHistory = [];
  }
  const gross = calculatePaycheck(config, now).grossPay;
  if (trial.preTax401k != null) next.preTaxDeductions = withRetirement(config.preTaxDeductions, gross, trial.preTax401k, { name: "401(k)", category: "TRADITIONAL_401K" });
  if (trial.afterTax401k != null) next.postTaxDeductions = withRetirement(config.postTaxDeductions, gross, trial.afterTax401k, { name: "Roth 401(k)", category: "ROTH_401K" });
  return next;
}

export function tryPay(config: SalaryConfig, trial: PayTrial, now = Date.now()): PaycheckCalculation {
  return calculatePaycheck(trialConfig(config, trial, now), now, config);
}

/**
 * Federal tax that overtime in every paycheck would save on a year's return: it
 * is withheld all the same, and the 2025–2028 deduction gives it back. Only the
 * half on top of the regular rate counts, whatever the multiplier.
 */
export function overtimeTaxBack(config: SalaryConfig, calc: PaycheckCalculation, now = Date.now()): number {
  if (config.taxOverrides?.isExemptFromFederal || config.taxOverrides?.customFederalTaxRate === 0) return 0;
  const year = new Date(now).getFullYear();
  const periods = PERIODS_PER_YEAR[config.payFrequency];
  const over = Math.min(Math.max(0, config.overtimeMultiplier - 1), 0.5);
  const premium = over > 0 ? (calc.overtimePay * periods * over) / config.overtimeMultiplier : 0;
  const agi = (calc.grossPay - calc.totalPreTaxDeductions) * periods;
  const taxable = Math.max(0, agi - federalStandardDeduction(config.filingStatus, year));
  const deduction = overtimeDeduction(premium, agi, config.filingStatus, year);
  return calculateFederalTax(taxable, config.filingStatus, year) - calculateFederalTax(Math.max(0, taxable - deduction), config.filingStatus, year);
}

/** A year's paydays, and the months that hold one more than usual. */
export function paydaysInYear(config: SalaryConfig, year: number, now = Date.now()): { days: number[]; extraMonths: number[] } {
  const anchor = resolvePaydayAnchor(config, new Date(now).getFullYear(), now);
  if (anchor == null) return { days: [], extraMonths: [] };
  const days = enumeratePaydays(anchor, config.payFrequency, new Date(year, 0, 1).getTime(), new Date(year, 11, 31).getTime());
  const usual = config.payFrequency === "WEEKLY" ? 4 : config.payFrequency === "MONTHLY" ? 1 : 2;
  const count = new Array<number>(12).fill(0);
  for (const d of days) count[new Date(d).getMonth()]!++;
  return { days, extraMonths: count.flatMap((n, m) => (n > usual ? [m] : [])) };
}
