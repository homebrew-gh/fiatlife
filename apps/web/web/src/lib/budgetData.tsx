import {
  createContext,
  useCallback,
  useContext,
  useEffect,
  useMemo,
  useRef,
  useState,
  type ReactNode,
} from "react";
import { ApiError, api } from "./api";
import { useOptionalNotices } from "./notices";
import {
  BUDGET_D_TAG,
  budgetFingerprint,
  currentPeriodMonth,
  defaultBudgetConfig,
  mergeBudget,
  normalizeBudgetConfig,
  parseBudgetRecord,
  type BudgetConfig,
} from "./budget";

type BudgetDataContextValue = {
  config: BudgetConfig;
  loading: boolean;
  error: string | null;
  saving: boolean;
  reload: () => Promise<void>;
  /** Fetch what someone else changed, keeping anything typed here. */
  catchUp: () => Promise<void>;
  setConfig: (updater: (c: BudgetConfig) => BudgetConfig) => void;
};

const BudgetDataContext = createContext<BudgetDataContextValue | null>(null);

const AUTO_SAVE_MS = 600;

export function BudgetDataProvider({ children }: { children: ReactNode }) {
  const [config, setConfigState] = useState<BudgetConfig>(defaultBudgetConfig());
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const [saving, setSaving] = useState(false);
  const [savedFingerprint, setSavedFingerprint] = useState("");
  const persistTimerRef = useRef<ReturnType<typeof setTimeout> | null>(null);
  const { notify, saved } = useOptionalNotices();
  /** The shared copy this screen's edits started from. */
  const sinceRef = useRef<BudgetConfig>(defaultBudgetConfig());
  /** Counts saves as they start and end, so a copy fetched around one is never used. */
  const savesRef = useRef(0);
  const savingRef = useRef(false);

  const pull = useCallback(async () => {
    const saves = savesRef.current;
    const records = await api.listAppData([BUDGET_D_TAG]);
    if (savingRef.current || savesRef.current !== saves) return;
    const text = records.find((r) => r.d_tag === BUDGET_D_TAG)?.plaintext;
    const stored = (text && parseBudgetRecord(text)) || defaultBudgetConfig();
    const was = sinceRef.current;
    sinceRef.current = stored;
    setConfigState((mine) => mergeBudget(stored, was, mine, currentPeriodMonth()));
    setSavedFingerprint(budgetFingerprint(stored));
  }, []);

  const catchUp = useCallback(async () => {
    if (!savingRef.current) await pull().catch(() => {}); // the screen keeps what it has
  }, [pull]);

  useEffect(() => {
    const back = () => {
      if (document.visibilityState === "visible") void catchUp();
    };
    window.addEventListener("focus", back);
    document.addEventListener("visibilitychange", back);
    return () => {
      window.removeEventListener("focus", back);
      document.removeEventListener("visibilitychange", back);
    };
  }, [catchUp]);

  const cancelPendingPersist = useCallback(() => {
    if (persistTimerRef.current) {
      clearTimeout(persistTimerRef.current);
      persistTimerRef.current = null;
    }
  }, []);

  const reload = useCallback(async () => {
    setError(null);
    setLoading(true);
    try {
      await pull();
    } catch (e) {
      setError(e instanceof ApiError ? e.message : "Could not load budget data.");
    } finally {
      setLoading(false);
    }
  }, [pull]);

  useEffect(() => {
    void reload();
  }, [reload]);

  const setConfig = useCallback((updater: (c: BudgetConfig) => BudgetConfig) => {
    setConfigState((prev) => normalizeBudgetConfig(updater(prev)));
  }, []);

  const persist = useCallback(
    async (next: BudgetConfig) => {
      cancelPendingPersist();
      const fingerprint = budgetFingerprint(next);
      if (fingerprint === savedFingerprint) return;

      const since = sinceRef.current;
      savesRef.current++;
      savingRef.current = true;
      setSaving(true);
      setError(null);
      try {
        const withId = next.id ? next : { ...next, id: crypto.randomUUID() };
        const kept = { ...withId, updatedAt: Date.now() };
        setConfigState(kept);
        setSavedFingerprint(budgetFingerprint(kept));
        await api.publishAppData({
          d_tag: BUDGET_D_TAG,
          plaintext: JSON.stringify(normalizeBudgetConfig(kept)),
          since: JSON.stringify(since),
        });
        sinceRef.current = kept;
        saved();
      } catch (e) {
        const msg =
          e instanceof ApiError ? e.message : "Could not save budget data.";
        setError(msg);
        notify(msg, "error");
        throw e;
      } finally {
        savesRef.current++;
        savingRef.current = false;
        setSaving(false);
      }
      void catchUp();
    },
    [cancelPendingPersist, catchUp, notify, saved, savedFingerprint],
  );

  // Nothing is saved until the first fetch completes, so an empty budget can't replace the real one.
  useEffect(() => {
    if (loading) return;
    if (saving) return; // one at a time: the next starts from what this one saved
    if (budgetFingerprint(config) === savedFingerprint) return;

    cancelPendingPersist();
    persistTimerRef.current = setTimeout(() => {
      persistTimerRef.current = null;
      void persist(config).catch(() => {}); // already shown
    }, AUTO_SAVE_MS);

    return cancelPendingPersist;
  }, [config, savedFingerprint, loading, saving, persist, cancelPendingPersist]);

  const value = useMemo(
    () => ({ config, loading, error, saving, reload, catchUp, setConfig }),
    [config, loading, error, saving, reload, catchUp, setConfig],
  );

  return (
    <BudgetDataContext.Provider value={value}>
      {children}
    </BudgetDataContext.Provider>
  );
}

export function useBudgetData(): BudgetDataContextValue {
  const ctx = useContext(BudgetDataContext);
  if (!ctx) throw new Error("useBudgetData must be used inside BudgetDataProvider");
  return ctx;
}
