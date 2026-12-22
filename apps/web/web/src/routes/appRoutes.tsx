import type { ReactNode } from "react";
import { Navigate, Route } from "react-router-dom";
import { AccountsRoute } from "./AccountsRoute";
import { BillDetailRoute } from "./BillDetailRoute";
import { CompanyHistoryDetailRoute } from "./CompanyHistoryDetailRoute";
import { CompanyHistoryRoute } from "./CompanyHistoryRoute";
import { DebtDetailRoute } from "./DebtDetailRoute";
import { DebtPlannerRoute } from "./DebtPlannerRoute";
import { MortgageCalculatorRoute } from "./MortgageCalculatorRoute";
import { BillsTab } from "./tabs/BillsTab";
import { DashboardTab } from "./tabs/DashboardTab";
import { GoalsTab } from "./tabs/GoalsTab";
import { PaycheckTab } from "./tabs/PaycheckTab";
import { SpendingTab } from "./tabs/SpendingTab";

/** The screens. */
export function appRoutes(shell: ReactNode, settings: ReactNode) {
  return (
    <Route path="/app" element={shell}>
      <Route index element={<DashboardTab />} />
      <Route path="bills" element={<BillsTab />} />
      <Route path="bills/companies" element={<CompanyHistoryRoute />} />
      <Route
        path="bills/companies/:companyKey"
        element={<CompanyHistoryDetailRoute />}
      />
      <Route path="bills/:billId" element={<BillDetailRoute />} />
      <Route path="paycheck" element={<PaycheckTab />} />
      <Route path="accounts" element={<AccountsRoute />} />
      <Route path="debt" element={<Navigate to="/app/accounts" replace />} />
      <Route path="debt/planner" element={<DebtPlannerRoute />} />
      <Route path="debt/mortgage-calculator" element={<MortgageCalculatorRoute />} />
      <Route path="debt/:accountId" element={<DebtDetailRoute />} />
      <Route path="net-worth" element={<Navigate to="/app/accounts" replace />} />
      <Route path="goals" element={<GoalsTab />} />
      <Route path="spending" element={<SpendingTab />} />
      <Route path="budget" element={<Navigate to="/app/spending" replace />} />
      <Route path="settings" element={settings} />
    </Route>
  );
}
