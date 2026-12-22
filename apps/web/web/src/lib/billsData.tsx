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
import { ApiError, api, type AppDataRecord } from "./api";
import { useOptionalNotices } from "./notices";
import { uploadFile } from "./files";
import {
  billDTag,
  markBillPaid,
  markBillUnpaid,
  newBillId,
  parseBillRecord,
  serializeBill,
  skippedNextDueDateMillis,
  type Bill,
  type BillFrequency,
  type BillStatusEvent,
  type BillItem,
  type StatementEntry,
} from "./bill";

type BillsDataContextValue = {
  bills: BillItem[];
  allBills: BillItem[];
  loading: boolean;
  error: string | null;
  saving: boolean;
  reload: () => Promise<void>;
  getBillById: (id: string) => BillItem | undefined;
  getBillsLinkedToAccount: (accountId: string) => BillItem[];
  saveBill: (bill: Bill) => Promise<void>;
  deleteBill: (item: BillItem) => Promise<void>;
  togglePaid: (item: BillItem) => Promise<void>;
  recordPayment: (
    item: BillItem,
    amount: number,
    newBalance?: number,
    paymentDate?: number,
  ) => Promise<void>;
  cancelSubscription: (item: BillItem, note?: string) => Promise<void>;
  reactivateSubscription: (item: BillItem) => Promise<void>;
  reactivateSubscriptionWithSchedule: (
    item: BillItem,
    frequency: BillFrequency,
    newBillingDateMillis: number,
  ) => Promise<void>;
  skipInterval: (item: BillItem) => Promise<void>;
  attachStatement: (item: BillItem, file: File) => Promise<void>;
  addBill: (bill: Omit<Bill, "id" | "createdAt" | "updatedAt">) => Promise<Bill>;
};

const BillsDataContext = createContext<BillsDataContextValue | null>(null);

function sortBills(list: BillItem[]): BillItem[] {
  return [...list].sort((a, b) =>
    a.bill.name.localeCompare(b.bill.name, undefined, { sensitivity: "base" }),
  );
}

/** Insert or replace a bill by id, keeping the list name-sorted. */
function upsertBillById(
  list: BillItem[],
  item: BillItem,
): BillItem[] {
  const idx = list.findIndex((i) => i.bill.id === item.bill.id);
  const next =
    idx >= 0
      ? [...list.slice(0, idx), item, ...list.slice(idx + 1)]
      : [...list, item];
  return sortBills(next);
}

/** Restore a single record to its previous value (or remove if it was new). */
function restoreBillById(
  list: BillItem[],
  id: string,
  prev: BillItem | undefined,
): BillItem[] {
  const without = list.filter((i) => i.bill.id !== id);
  return prev ? sortBills([...without, prev]) : without;
}

function parseAllBills(records: AppDataRecord[]): BillItem[] {
  return sortBills(
    records.flatMap((r) => (r.d_tag && r.plaintext && parseBillRecord(r.d_tag, r.plaintext)) || []),
  );
}

export function BillsDataProvider({ children }: { children: ReactNode }) {
  const [allBills, setAllBills] = useState<BillItem[]>([]);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const [saving, setSaving] = useState(false);
  const { notify, saved } = useOptionalNotices();

  const allBillsRef = useRef(allBills);
  useEffect(() => {
    allBillsRef.current = allBills;
  }, [allBills]);

  const reload = useCallback(async () => {
    setError(null);
    setLoading(true);
    try {
      setAllBills(parseAllBills(await api.listAppData(["fiatlife/bill/"])));
    } catch (e) {
      setError(e instanceof ApiError ? e.message : "Could not load bills.");
      setAllBills([]);
    } finally {
      setLoading(false);
    }
  }, []);

  useEffect(() => {
    void reload();
  }, [reload]);

  const bills = useMemo(
    () => allBills.filter((item) => !item.bill.isCancelled),
    [allBills],
  );

  const saveBill = useCallback(
    async (bill: Bill) => {
      // Optimistic: reflect the change in the UI immediately, then publish.
      const prevItem = allBillsRef.current.find((i) => i.bill.id === bill.id);
      const optimistic: BillItem = { bill, dTag: billDTag(bill.id) };
      setAllBills((list) => upsertBillById(list, optimistic));
      setSaving(true);
      setError(null);
      try {
        await api.publishAppData({
          d_tag: optimistic.dTag,
          plaintext: serializeBill(bill),
        });
        saved();
      } catch (e) {
        // Roll back just this record and surface the failure.
        setAllBills((list) => restoreBillById(list, bill.id, prevItem));
        const msg = e instanceof ApiError ? e.message : "Save failed.";
        setError(msg);
        notify(msg, "error");
        throw e;
      } finally {
        setSaving(false);
      }
    },
    [notify, saved],
  );

  const getBillById = useCallback(
    (id: string) => allBills.find((item) => item.bill.id === id),
    [allBills],
  );

  const getBillsLinkedToAccount = useCallback(
    (accountId: string) =>
      allBills.filter((item) => item.bill.linkedCreditAccountId === accountId),
    [allBills],
  );

  const deleteBill = useCallback(
    async (item: BillItem) => {
      const prevItem = allBillsRef.current.find(
        (i) => i.bill.id === item.bill.id,
      );
      setAllBills((list) => list.filter((i) => i.bill.id !== item.bill.id));
      setSaving(true);
      setError(null);
      try {
        await api.publishAppData({
          d_tag: item.dTag,
          plaintext: JSON.stringify({ deleted: true }),
        });
        saved();
      } catch (e) {
        setAllBills((list) => restoreBillById(list, item.bill.id, prevItem));
        const msg = e instanceof ApiError ? e.message : "Delete failed.";
        setError(msg);
        notify(msg, "error");
        throw e;
      } finally {
        setSaving(false);
      }
    },
    [notify, saved],
  );

  const togglePaid = useCallback(
    async (item: BillItem) => {
      const now = Date.now();
      const updated = item.bill.isPaid
        ? markBillUnpaid(item.bill, now)
        : markBillPaid(item.bill, undefined, now);
      await saveBill(updated);
    },
    [saveBill],
  );

  const recordPayment = useCallback(
    async (
      item: BillItem,
      amount: number,
      newBalance?: number,
      paymentDate?: number,
    ) => {
      const paidAt = paymentDate ?? Date.now();
      let updated = markBillPaid(item.bill, amount, paidAt);
      if (newBalance != null && updated.creditCardDetails) {
        updated = {
          ...updated,
          creditCardDetails: {
            ...updated.creditCardDetails,
            currentBalance: newBalance,
          },
        };
      }
      await saveBill(updated);
    },
    [saveBill],
  );

  const appendStatus = (
    bill: Bill,
    type: string,
    note: string,
    now: number,
  ): BillStatusEvent[] => {
    const history = [...(bill.statusHistory ?? [])];
    history.push({ date: now, type, note });
    return history;
  };

  const cancelSubscription = useCallback(
    async (item: BillItem, note = "") => {
      const now = Date.now();
      const updated: Bill = {
        ...item.bill,
        isCancelled: true,
        cancelledAt: now,
        statusHistory: appendStatus(item.bill, "cancelled", note, now),
        updatedAt: now,
      };
      await saveBill(updated);
    },
    [saveBill],
  );

  const reactivateSubscription = useCallback(
    async (item: BillItem) => {
      const now = Date.now();
      const updated: Bill = {
        ...item.bill,
        isCancelled: false,
        cancelledAt: null,
        statusHistory: appendStatus(item.bill, "activated", "", now),
        updatedAt: now,
      };
      await saveBill(updated);
    },
    [saveBill],
  );

  const reactivateSubscriptionWithSchedule = useCallback(
    async (
      item: BillItem,
      frequency: BillFrequency,
      newBillingDateMillis: number,
    ) => {
      const dueDay = new Date(newBillingDateMillis).getDate();
      const now = Date.now();
      const updated: Bill = {
        ...item.bill,
        isCancelled: false,
        cancelledAt: null,
        isRecurring: true,
        frequency,
        dueDay: Math.min(Math.max(dueDay, 1), 31),
        initialPurchaseDateMillis: newBillingDateMillis,
        renewalDateMillis: newBillingDateMillis,
        isPaid: false,
        lastPaidDate: null,
        statusHistory: appendStatus(item.bill, "activated", "Subscription reactivated", now),
        updatedAt: now,
      };
      await saveBill(updated);
    },
    [saveBill],
  );

  const skipInterval = useCallback(
    async (item: BillItem) => {
      const skipped = skippedNextDueDateMillis(item.bill);
      if (skipped == null) return;
      const now = Date.now();
      const updated: Bill = {
        ...item.bill,
        renewalDateMillis: skipped,
        statusHistory: appendStatus(item.bill, "skipped_interval", "", now),
        updatedAt: now,
      };
      await saveBill(updated);
    },
    [saveBill],
  );

  const attachStatement = useCallback(
    async (item: BillItem, file: File) => {
      const hash = await uploadFile(file);
      const now = Date.now();
      const entry: StatementEntry = {
        hash,
        addedAt: now,
        label: file.name || "Statement",
      };
      const updated: Bill = {
        ...item.bill,
        statementEntries: [...(item.bill.statementEntries ?? []), entry],
        updatedAt: now,
      };
      await saveBill(updated);
    },
    [saveBill],
  );

  const addBill = useCallback(
    async (partial: Omit<Bill, "id" | "createdAt" | "updatedAt">) => {
      const now = Date.now();
      const bill: Bill = {
        ...partial,
        id: newBillId(),
        isRecurring: partial.isRecurring ?? true,
        isCancelled: false,
        isPaid: false,
        paymentHistory: partial.paymentHistory ?? [],
        statementEntries: partial.statementEntries ?? [],
        statusHistory: partial.statusHistory ?? [],
        createdAt: now,
        updatedAt: now,
      };
      await saveBill(bill);
      return bill;
    },
    [saveBill],
  );

  const value = useMemo(
    () => ({
      bills,
      allBills,
      loading,
      error,
      saving,
      reload,
      getBillById,
      getBillsLinkedToAccount,
      saveBill,
      deleteBill,
      togglePaid,
      recordPayment,
      cancelSubscription,
      reactivateSubscription,
      reactivateSubscriptionWithSchedule,
      skipInterval,
      attachStatement,
      addBill,
    }),
    [
      bills,
      allBills,
      loading,
      error,
      saving,
      reload,
      getBillById,
      getBillsLinkedToAccount,
      saveBill,
      deleteBill,
      togglePaid,
      recordPayment,
      cancelSubscription,
      reactivateSubscription,
      reactivateSubscriptionWithSchedule,
      skipInterval,
      attachStatement,
      addBill,
    ],
  );

  return (
    <BillsDataContext.Provider value={value}>
      {children}
    </BillsDataContext.Provider>
  );
}

export function useBillsData(): BillsDataContextValue {
  const ctx = useContext(BillsDataContext);
  if (!ctx) {
    throw new Error("useBillsData must be used inside <BillsDataProvider>");
  }
  return ctx;
}
