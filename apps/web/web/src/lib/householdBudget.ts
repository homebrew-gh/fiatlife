/** The budget against everyone's pay and every bill, whichever person's figures a screen shows. */
import { useMemo } from "react";
import { carriedBill, generalCategoryForBill, monthlyEquivalent, type BillGeneralCategory } from "./bill";
import { useBillsData } from "./billsData";
import { computeBudgetSummary } from "./budget";
import { useBudgetData } from "./budgetData";
import { savedFromPay, type Place } from "./deposits";
import { computeMonthlyTakeHome, type SalaryConfig } from "./salary";
import { useSalaryData } from "./salaryData";
import { useBankSpending } from "./spendingData";
import { usePlaces } from "./useAccounts";
import { useView, type View } from "./view";

const sharedPay = (mine: SalaryConfig, others: View["othersPay"]) => [...(mine.hourlyRate > 0 || mine.updatedAt > 0 || Boolean(mine.id) ? [mine] : []), ...others.flatMap((o) => o.pay ?? [])];

/** What their pay sends straight to savings, investments and bitcoin this month. */
export function householdSaved(mine: SalaryConfig, others: View["othersPay"], places: Place[]): { soFar: number; expected: number } {
  const all = sharedPay(mine, others).map((p) => savedFromPay(p, places));
  return { soFar: all.reduce((sum, s) => sum + s.soFar, 0), expected: all.reduce((sum, s) => sum + s.expected, 0) };
}

/** This month's take-home of everyone who shares theirs, and the names of those who don't. */
export function householdTakeHome(mine: SalaryConfig, others: View["othersPay"]): { takeHome: number; missing: string[] } {
  const pays = sharedPay(mine, others);
  return {
    takeHome: pays.reduce((sum, p) => sum + computeMonthlyTakeHome(p).totalTakeHome, 0),
    missing: others.filter((o) => !o.pay).map((o) => o.name),
  };
}

export function useHouseholdBudget() {
  const { config } = useBudgetData();
  const { bills } = useBillsData();
  const salary = useSalaryData();
  const { othersPay, people } = useView();
  const bank = useBankSpending();

  const billCategoryTotals = useMemo(() => {
    const totals: Partial<Record<BillGeneralCategory, number>> = {};
    for (const { bill } of bills) {
      if (bill.isCancelled) continue;
      const cat = generalCategoryForBill(bill);
      totals[cat] = (totals[cat] ?? 0) + monthlyEquivalent(carriedBill(bill));
    }
    return totals;
  }, [bills]);
  const places = usePlaces();
  const { takeHome, missing } = useMemo(() => householdTakeHome(salary.config, othersPay), [salary.config, othersPay]);
  const saved = useMemo(() => householdSaved(salary.config, othersPay, places), [salary.config, othersPay, places]);
  const summary = useMemo(() => computeBudgetSummary({ config, billCategoryTotals, takeHome, people, bank, savedFromPay: saved.soFar }), [config, billCategoryTotals, takeHome, people, bank, saved.soFar]);
  return { summary, missing, people, savedByMonthEnd: saved.expected };
}
