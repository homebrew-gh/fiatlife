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
import {
  PHYSICAL_CASH_D_TAG_PREFIX,
  newPhysicalCashId,
  parsePhysicalCashRecord,
  physicalCashDTag,
  serializePhysicalCash,
  type PhysicalCash,
} from "./physicalCash";
import { useOptionalSyncStatus } from "./syncStatus";

type PhysicalCashDataContextValue = {
  holdings: PhysicalCash[];
  loading: boolean;
  error: string | null;
  saving: boolean;
  reload: () => Promise<void>;
  saveHolding: (holding: PhysicalCash) => Promise<PhysicalCash>;
  deleteHolding: (holding: PhysicalCash) => Promise<void>;
};

const PhysicalCashDataContext =
  createContext<PhysicalCashDataContextValue | null>(null);

function sortHoldings(list: PhysicalCash[]): PhysicalCash[] {
  return [...list].sort((a, b) =>
    a.name.localeCompare(b.name, undefined, { sensitivity: "base" }),
  );
}

export function PhysicalCashDataProvider({ children }: { children: ReactNode }) {
  const [holdings, setHoldings] = useState<PhysicalCash[]>([]);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const [saving, setSaving] = useState(false);
  const { notify, refresh } = useOptionalSyncStatus();

  const holdingsRef = useRef(holdings);
  useEffect(() => {
    holdingsRef.current = holdings;
  }, [holdings]);

  const reload = useCallback(async () => {
    setError(null);
    setLoading(true);
    try {
      const records = await api.listAppData([PHYSICAL_CASH_D_TAG_PREFIX]);
      const parsed: PhysicalCash[] = [];
      for (const record of records) {
        const dTag = record.d_tag?.trim() ?? "";
        if (!dTag.startsWith(PHYSICAL_CASH_D_TAG_PREFIX) || !record.plaintext) {
          continue;
        }
        const holding = parsePhysicalCashRecord(dTag, record.plaintext);
        if (holding) parsed.push(holding);
      }
      setHoldings(sortHoldings(parsed));
    } catch (e) {
      setError(e instanceof ApiError ? e.message : "Could not load physical cash.");
      setHoldings([]);
    } finally {
      setLoading(false);
    }
  }, []);

  useEffect(() => {
    void reload();
  }, [reload]);

  const saveHolding = useCallback(
    async (holding: PhysicalCash) => {
      const now = Date.now();
      const normalized: PhysicalCash = {
        ...holding,
        id: holding.id || newPhysicalCashId(),
        name: holding.name.trim(),
        notes: holding.notes.trim(),
        amount: Math.round(holding.amount * 100) / 100,
        createdAt: holding.createdAt || now,
        updatedAt: now,
      };
      const prev = holdingsRef.current.find((h) => h.id === normalized.id);
      setHoldings((list) =>
        sortHoldings([...list.filter((h) => h.id !== normalized.id), normalized]),
      );
      setSaving(true);
      setError(null);
      try {
        await api.publishAppData({
          d_tag: physicalCashDTag(normalized.id),
          plaintext: serializePhysicalCash(normalized),
        });
        refresh({ afterPublish: true });
        return normalized;
      } catch (e) {
        setHoldings((list) => {
          const without = list.filter((h) => h.id !== normalized.id);
          return prev ? sortHoldings([...without, prev]) : without;
        });
        const msg = e instanceof ApiError ? e.message : "Save failed.";
        setError(msg);
        notify(msg, "error");
        throw e;
      } finally {
        setSaving(false);
      }
    },
    [notify, refresh],
  );

  const deleteHolding = useCallback(
    async (holding: PhysicalCash) => {
      const prev = holdingsRef.current.find((h) => h.id === holding.id);
      setHoldings((list) => list.filter((h) => h.id !== holding.id));
      setSaving(true);
      setError(null);
      try {
        await api.publishAppData({
          d_tag: physicalCashDTag(holding.id),
          plaintext: JSON.stringify({ deleted: true }),
        });
        refresh({ afterPublish: true });
      } catch (e) {
        setHoldings((list) => {
          const without = list.filter((h) => h.id !== holding.id);
          return prev ? sortHoldings([...without, prev]) : without;
        });
        const msg = e instanceof ApiError ? e.message : "Delete failed.";
        setError(msg);
        notify(msg, "error");
        throw e;
      } finally {
        setSaving(false);
      }
    },
    [notify, refresh],
  );

  const value = useMemo(
    () => ({
      holdings,
      loading,
      error,
      saving,
      reload,
      saveHolding,
      deleteHolding,
    }),
    [holdings, loading, error, saving, reload, saveHolding, deleteHolding],
  );

  return (
    <PhysicalCashDataContext.Provider value={value}>
      {children}
    </PhysicalCashDataContext.Provider>
  );
}

export function usePhysicalCashData(): PhysicalCashDataContextValue {
  const ctx = useContext(PhysicalCashDataContext);
  if (!ctx) {
    throw new Error(
      "usePhysicalCashData must be used inside <PhysicalCashDataProvider>",
    );
  }
  return ctx;
}
