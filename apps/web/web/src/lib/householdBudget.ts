/** The budget against everyone's pay and every bill, whichever person's figures a screen shows. */
import { useMemo } from "react";
import { carriedBill, generalCategoryForBill, monthlyEquivalent, type BillGeneralCategory } from "./bill";
import { useBillsData } from "./billsData";
import { computeBudgetSummary } from "./budget";
import { useBudgetData } from "./budgetData";
import { computeMonthlyTakeHome, type SalaryConfig } from "./salary";
import { useSalaryData } from "./salaryData";
import { useBankSpending } from "./spendingData";
import { useView, type View } from "./view";

/** This month's take-home of everyone who shares theirs, and the names of those who don't. */
export function householdTakeHome(mine: SalaryConfig, others: View["othersPay"]): { takeHome: number; missing: string[] } {
  const configured = mine.hourlyRate > 0 || mine.updatedAt > 0 || Boolean(mine.id);
  const pays = [...(configured ? [mine] : []), ...others.flatMap((o) => o.pay ?? [])];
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
  const { takeHome, missing } = useMemo(() => householdTakeHome(salary.config, othersPay), [salary.config, othersPay]);
  const summary = useMemo(() => computeBudgetSummary({ config, billCategoryTotals, takeHome, people, bank }), [config, billCategoryTotals, takeHome, people, bank]);
  return { summary, missing, people };
}
