/** Trying out a different paycheck, and which months bring an extra one. */
import {
  calculatePaycheck,
  deductionCategory,
  effectiveRateAt,
  enumeratePaydays,
  resolvePaydayAnchor,
  type Deduction,
  type PaycheckCalculation,
  type SalaryConfig,
} from "./salary";

/** What is being tried; anything left out stays as it is. */
export type PayTrial = { rate?: number; overtime?: number; /** Percent of gross. */ retirement?: number };

const isRetirement = (d: Deduction) => d.isEnabled && /401K/.test(deductionCategory(d));

/** What goes to a 401(k) now, as a percent of `gross`. */
export function retirementPercent(config: SalaryConfig, gross: number): number {
  return [...config.preTaxDeductions, ...config.postTaxDeductions]
    .filter(isRetirement)
    .reduce((sum, d) => sum + (d.isPercentage ? d.amount : gross > 0 ? (d.amount / gross) * 100 : 0), 0);
}

export function tryPay(config: SalaryConfig, trial: PayTrial, now = Date.now()): PaycheckCalculation {
  const next: SalaryConfig = { ...config, overtimeHours: trial.overtime ?? config.overtimeHours };
  if (trial.rate != null) {
    const rate = effectiveRateAt(config, now);
    Object.assign(next, rate, rate.payType === "SALARY" ? { annualSalary: trial.rate } : { hourlyRate: trial.rate });
    // The raises on record would win over the rate being tried.
    next.payRateHistory = [];
  }
  if (trial.retirement != null) {
    const gross = calculatePaycheck(config, now).grossPay;
    const was = retirementPercent(config, gross);
    if (was > 0) {
      // Each keeps its share, so a Roth and a regular 401(k) move together.
      const share = (d: Deduction): Deduction =>
        isRetirement(d) ? { ...d, isPercentage: true, amount: ((d.isPercentage ? d.amount : (d.amount / gross) * 100) / was) * trial.retirement! } : d;
      next.preTaxDeductions = config.preTaxDeductions.map(share);
      next.postTaxDeductions = config.postTaxDeductions.map(share);
    } else {
      next.preTaxDeductions = [...config.preTaxDeductions, { id: "trial", name: "401(k)", category: "TRADITIONAL_401K", amount: trial.retirement, isPercentage: true, isEnabled: true }];
    }
  }
  return calculatePaycheck(next, now);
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
