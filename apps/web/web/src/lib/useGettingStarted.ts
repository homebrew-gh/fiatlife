/** The Getting started card's state, read from and kept in the person's settings on the server. */
import { useCallback, useEffect, useRef } from "react";
import { useAppSettingsData } from "./appSettingsData";
import { useBankAccountsData } from "./bankAccountsData";
import { useBillsData } from "./billsData";
import { useBitcoinData } from "./bitcoinData";
import { useBudgetData } from "./budgetData";
import { useDebtData } from "./debtData";
import { FRESH, GETTING_STARTED, isShown, readGettingStarted, startsNow, type GettingStarted } from "./gettingStarted";
import { useGoalsData } from "./goalsData";
import { usePhysicalCashData } from "./physicalCashData";
import { useSalaryData } from "./salaryData";

/** `mayStart` is false for someone who can only look: they have nothing to set up. */
export function useGettingStarted(mayStart: boolean) {
  const { settings, loading, error, changeFlag } = useAppSettingsData();
  const bills = useBillsData();
  const goals = useGoalsData();
  const salary = useSalaryData();
  const budget = useBudgetData();
  const bank = useBankAccountsData();
  const btc = useBitcoinData();
  const cash = usePhysicalCashData();
  const debt = useDebtData();
  const pay = salary.config;

  const kept = readGettingStarted(settings.flags[GETTING_STARTED]);
  // Another browser may have ticked something meanwhile, so only what changed here is put on what is kept.
  const save = useCallback((edit: Partial<GettingStarted>) => changeFlag(GETTING_STARTED, (now) => JSON.stringify({ ...(readGettingStarted(now) ?? FRESH), ...edit })).catch(() => {}), [changeFlag]);

  const start =
    mayStart &&
    !loading &&
    !error &&
    startsNow(kept, [
      { ...bills, some: bills.bills.length > 0 },
      { ...goals, some: goals.goals.length > 0 },
      { ...salary, some: pay.hourlyRate > 0 || (pay.annualSalary ?? 0) > 0 || (pay.paycheckLog ?? []).length > 0 },
      { ...budget, some: budget.config.id !== "" },
      { ...bank, some: bank.accounts.length > 0 },
      { ...btc, some: btc.wallets.length > 0 },
      { ...cash, some: cash.holdings.length > 0 },
      { ...debt, some: debt.accounts.length > 0 },
    ]);
  const started = useRef(false);
  useEffect(() => {
    if (!start || started.current) return;
    started.current = true;
    void save({});
  }, [start, save]);

  const hasBill = bills.bills.length > 0;
  const state = start ? FRESH : kept;
  return { state: isShown(state, hasBill) ? state : null, hasBill, save };
}
