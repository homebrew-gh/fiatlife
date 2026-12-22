/** What the household's transactions came to, shared by Home, Spending and the budget. */
import { createContext, useCallback, useContext, useEffect, useMemo, useState, type ReactNode } from "react";
import { OWN_SERVER } from "./api";
import { currentPeriodMonth } from "./budget";
import { useSimpleFinData } from "./simplefinData";
import { listSpending, type SpendingMonth } from "./transactions";

type Value = {
  /** The last six months, this one last. Null until known, and always on a relay. */
  months: SpendingMonth[] | null;
  /** Whether any transaction has come in: without one, the budget is kept by hand. */
  hasAny: boolean;
  /** Changes whenever transactions may have. */
  version: number;
  changed: () => void;
};

const Context = createContext<Value>({ months: null, hasAny: false, version: 0, changed: () => {} });
const NOTHING = new Map<string, number>();

export function SpendingDataProvider({ children }: { children: ReactNode }) {
  const { status } = useSimpleFinData();
  const fetched = status?.last_fetched_at_ms ?? 0;
  const [version, setVersion] = useState(0);
  const [months, setMonths] = useState<SpendingMonth[] | null>(null);
  const changed = useCallback(() => setVersion((v) => v + 1), []);

  // An agent, or someone else, may have sorted some while this page was in the background.
  useEffect(() => {
    if (!OWN_SERVER) return;
    const back = () => document.visibilityState === "visible" && changed();
    document.addEventListener("visibilitychange", back);
    return () => document.removeEventListener("visibilitychange", back);
  }, [changed]);
  useEffect(() => {
    if (fetched) changed();
  }, [fetched, changed]);

  useEffect(() => {
    if (!OWN_SERVER) return;
    let live = true;
    listSpending(6).then((m) => live && setMonths(m), () => {}); // what was known stays
    return () => {
      live = false;
    };
  }, [version]);

  const hasAny = months?.some((m) => m.categories.size > 0 || m.income > 0 || m.unsorted > 0) ?? false;
  const value = useMemo(() => ({ months, hasAny, version, changed }), [months, hasAny, version, changed]);
  return <Context.Provider value={value}>{children}</Context.Provider>;
}

export const useSpendingData = () => useContext(Context);

/** This month's bank spending by category. */
export function useBankSpending(): Map<string, number> {
  const { months } = useSpendingData();
  const last = months?.[months.length - 1];
  return last?.month === currentPeriodMonth() ? last.categories : NOTHING;
}
