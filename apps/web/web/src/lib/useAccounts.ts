/** Every account the chosen view shows, and the net worth they add up to. */
import { useMemo } from "react";
import { useBankAccountsData } from "./bankAccountsData";
import { useBitcoinData } from "./bitcoinData";
import { useDebtData } from "./debtData";
import { placesFrom } from "./deposits";
import { computeNetWorth } from "./netWorth";
import { usePhysicalCashData } from "./physicalCashData";
import { recordId, useShown } from "./view";

export function useAccounts() {
  const bank = useBankAccountsData();
  const btc = useBitcoinData();
  const cash = usePhysicalCashData();
  const debt = useDebtData();
  const bankAccounts = useShown("bank_account", bank.accounts, recordId);
  const wallets = useShown("btc_wallet", btc.wallets, recordId);
  const holdings = useShown("cash_holding", cash.holdings, recordId);
  const debts = useShown("credit_account", debt.accounts, recordId);
  const usdPerBtc = btc.price?.usd ?? null;
  const netWorth = useMemo(
    () => computeNetWorth({ bankAccounts, wallets, usdPerBtc, creditAccounts: debts, physicalCash: holdings }),
    [bankAccounts, wallets, usdPerBtc, debts, holdings],
  );
  const reload = () => Promise.all([bank.reload(), btc.reload(), btc.refreshPrice(), cash.reload(), debt.reload()]);
  return {
    bankAccounts,
    wallets,
    holdings,
    debts,
    /** Everyone's, for a bill that pays an account outside the view. */
    allDebts: debt.accounts,
    usdPerBtc,
    netWorth,
    loading: bank.loading || btc.loading || cash.loading || debt.loading,
    error: bank.error ?? debt.error ?? cash.error ?? btc.error,
    reload,
  };
}

/** Every account pay can be sent to, whichever person's the view shows. */
export function usePlaces() {
  const { accounts } = useBankAccountsData();
  const { wallets } = useBitcoinData();
  return useMemo(() => placesFrom(accounts, wallets), [accounts, wallets]);
}
