import { useCallback, useEffect, useState } from "react";
import { ApiError } from "../../lib/apiError";
import { frequencyLabel, subcategoryLabel, type Bill, type BillFrequency, type BillSubcategory } from "../../lib/bill";
import { addStatement, draftStatementFile, likelyBill, listStatementDrafts, takesStatements, type StatementDraft, type StatementForm } from "../../lib/billStatements";
import { useBillsData } from "../../lib/billsData";
import { parseDateInput } from "../../lib/dateInput";
import { discardDraft } from "../../lib/drafts";
import { saveFile } from "../../lib/files";
import { formatUsd } from "../../lib/format";
import { useOptionalNotices } from "../../lib/notices";
import { useSaveBill } from "../../lib/useSaveBill";
import { DateInput } from "../DateInput";
import { dayName } from "../networth/NetWorthChart";
import { DataTable, ErrorBanner, Panel } from "../ui";
import { householdOf } from "./BillHousehold";

const NEW = "new";
const KINDS: BillSubcategory[] = ["ELECTRIC", "GAS_HEATING", "WATER_SEWER", "TRASH", "INTERNET", "PHONE", "OTHER"];
const FREQUENCIES: BillFrequency[] = ["MONTHLY", "BIMONTHLY", "QUARTERLY"];

const onDay = (day: string) => {
  const ms = parseDateInput(day);
  return ms == null ? "" : dayName(ms, true);
};

/** Bills an agent read from their statements. Nothing changes until the person has added one. */
export function StatementsToReview() {
  const { allBills, loading, reload } = useBillsData();
  const { notify } = useOptionalNotices();
  const [drafts, setDrafts] = useState<StatementDraft[]>([]);
  const [open, setOpen] = useState<StatementDraft | null>(null);
  const [error, setError] = useState<string | null>(null);

  const refresh = useCallback(async () => {
    try {
      setDrafts(await listStatementDrafts());
      setError(null);
    } catch (e) {
      setError((e as Error).message);
    }
  }, []);
  // Also on coming back to the page, since the agent works somewhere else.
  useEffect(() => {
    void refresh();
    const again = () => void refresh();
    window.addEventListener("focus", again);
    return () => window.removeEventListener("focus", again);
  }, [refresh]);

  const bills = allBills.map((b) => b.bill).filter(takesStatements);
  const nameOf = (d: StatementDraft) => bills.find((b) => b.id === likelyBill(d, bills))?.name ?? (d.biller || "A bill");
  const discard = async (d: StatementDraft) => {
    if (!window.confirm(`Discard the ${nameOf(d)} statement due ${onDay(d.form.dueDate)}? The bill won't change.`)) return;
    try {
      await discardDraft(d.id);
    } catch (e) {
      notify((e as Error).message, "error");
    }
    await refresh();
  };

  if (error) return <ErrorBanner message={error} />;
  if (drafts.length === 0) return null;
  return (
    <>
      <Panel title="Statements to review" note="Filled in from your bills. They count once you add them.">
        <DataTable label="Statements to review" columns={[{ label: "Bill" }, { label: "Due" }, { label: "Billing period", wide: true }, { label: "Amount", num: true }, { label: "", num: true }]}>
          {drafts.map((d) => (
            <tr key={d.id}>
              <td>
                <span className="font-medium">{nameOf(d)}</span>
                <span className="block text-xs text-muted">{[d.from ? `From ${d.from}` : "", d.file ? "statement attached" : ""].filter(Boolean).join(", ")}</span>
              </td>
              <td className="whitespace-nowrap">{onDay(d.form.dueDate)}</td>
              <td className="text-muted max-sm:hidden">{period(d.form)}</td>
              <td className="num font-semibold">{formatUsd(d.form.amount)}</td>
              <td className="text-right whitespace-nowrap">
                <button type="button" className="text-sm text-muted hover:text-error mr-4" aria-label={`Discard the ${nameOf(d)} statement`} onClick={() => void discard(d)}>Discard</button>
                <button type="button" className="btn-primary text-sm py-1" disabled={loading} aria-label={`Review the ${nameOf(d)} statement`} onClick={() => setOpen(d)}>Review</button>
              </td>
            </tr>
          ))}
        </DataTable>
      </Panel>
      {open ? (
        <ReviewStatement
          key={open.id}
          draft={open}
          bills={bills}
          onClose={() => setOpen(null)}
          onAdded={async (name, f) => {
            setOpen(null);
            notify(`Added ${name}: ${formatUsd(f.amount)}, due ${onDay(f.dueDate)}`, "success");
            await Promise.all([reload(), refresh()]);
          }}
        />
      ) : null}
    </>
  );
}

export function period(f: StatementForm): string {
  const short = (d: string) => dayName(parseDateInput(d) ?? 0);
  if (f.periodStart && f.periodEnd) return `${short(f.periodStart)} to ${short(f.periodEnd)}`;
  return f.periodEnd ? `To ${short(f.periodEnd)}` : f.periodStart ? `From ${short(f.periodStart)}` : "";
}

function ReviewStatement({ draft, bills, onClose, onAdded }: { draft: StatementDraft; bills: Bill[]; onClose: () => void; onAdded: (name: string, f: StatementForm) => Promise<void> }) {
  const saveBill = useSaveBill();
  const [bill, setBill] = useState(() => likelyBill(draft, bills) ?? NEW);
  const [name, setName] = useState(draft.biller);
  const [kind, setKind] = useState<BillSubcategory>(draft.kind ?? "ELECTRIC");
  const [frequency, setFrequency] = useState<BillFrequency>("MONTHLY");
  const [amount, setAmount] = useState(draft.form.amount.toFixed(2));
  const [dates, setDates] = useState({ dueDate: draft.form.dueDate, periodStart: draft.form.periodStart, periodEnd: draft.form.periodEnd });
  const [note, setNote] = useState(draft.form.note);
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const known = bills.find((b) => b.id === bill);
  const kinds = KINDS.includes(kind) ? KINDS : [kind, ...KINDS];

  const view = async () => {
    try {
      saveFile(await draftStatementFile(draft.id), draft.file?.name ?? "statement");
    } catch (e) {
      setError((e as Error).message);
    }
  };
  const submit = async (e: React.FormEvent) => {
    e.preventDefault();
    const f: StatementForm = { amount: Number.parseFloat(amount), ...dates, note };
    const due = parseDateInput(f.dueDate);
    if (!(f.amount > 0)) return setError("Enter the amount due.");
    if (due == null) return setError("Enter the due date.");
    if (bill === NEW && !name.trim()) return setError("Give the bill a name.");
    setSaving(true);
    setError(null);
    try {
      let id = bill;
      if (bill === NEW) {
        id = await saveBill(
          {
            name: name.trim(), amount: f.amount, frequency, subcategory: kind, dueDay: new Date(due).getDate(), notes: "", autoPay: false, isRecurring: true,
            billerName: draft.biller, linkedBillerId: null, renewalDateMillis: null, initialPurchaseDateMillis: null, recurrenceUnit: null, recurrenceIntervalCount: 1,
            rateValidUntilMillis: null, accountName: "", payFromBankAccountId: null, payFromCreditAccountId: null, creditCardDetails: null, household: householdOf(undefined),
          },
          null,
        );
        // Trying again after a refusal must not add the bill twice.
        setBill(id);
      }
      await addStatement(draft, id, f);
      await onAdded(known?.name ?? name.trim(), f);
    } catch (err) {
      setError(err instanceof ApiError ? err.message : "Could not add the statement.");
      setSaving(false);
    }
  };

  return (
    <div className="modal-overlay fixed inset-0 z-50 flex items-end sm:items-center justify-center p-4" role="dialog" aria-modal="true" aria-labelledby="review-statement-title">
      <div className="card w-full max-w-md p-5 max-h-[92vh] overflow-y-auto">
        <h2 id="review-statement-title" className="page-title text-xl">Review Statement</h2>
        <p className="text-muted text-sm mt-1">Check it against the statement, fix what&apos;s wrong, then add it.</p>
        {draft.message ? (
          <p className="notice-panel p-3 text-sm mt-3"><span className="font-medium">From the agent:</span> {draft.message}</p>
        ) : null}
        <form className="mt-4 space-y-4" onSubmit={(e) => void submit(e)}>
          <div>
            <label className="label" htmlFor="statement-bill">Bill</label>
            <select id="statement-bill" className="input" value={bill} onChange={(e) => setBill(e.target.value)}>
              {bills.map((b) => <option key={b.id} value={b.id}>{b.name}</option>)}
              {bill !== NEW && !known ? <option value={bill}>{name}</option> : null}
              <option value={NEW}>Add a new bill…</option>
            </select>
          </div>
          {bill === NEW ? (
            <>
              <div>
                <label className="label" htmlFor="statement-name">Name of the new bill</label>
                <input id="statement-name" className="input" value={name} onChange={(e) => setName(e.target.value)} />
              </div>
              <div className="grid grid-cols-2 gap-3">
                <div>
                  <label className="label" htmlFor="statement-kind">What it&apos;s for</label>
                  <select id="statement-kind" className="input" value={kind} onChange={(e) => setKind(e.target.value as BillSubcategory)}>
                    {kinds.map((k) => <option key={k} value={k}>{subcategoryLabel(k)}</option>)}
                  </select>
                </div>
                <div>
                  <label className="label" htmlFor="statement-frequency">How often</label>
                  <select id="statement-frequency" className="input" value={frequency} onChange={(e) => setFrequency(e.target.value as BillFrequency)}>
                    {FREQUENCIES.map((k) => <option key={k} value={k}>{frequencyLabel(k)}</option>)}
                  </select>
                </div>
              </div>
            </>
          ) : null}
          <div className="grid grid-cols-2 gap-3">
            <div>
              <label className="label" htmlFor="statement-amount">Amount due</label>
              <input id="statement-amount" className="input money" type="number" inputMode="decimal" min="0" step="0.01" required value={amount} onChange={(e) => setAmount(e.target.value)} />
            </div>
            <DateInput label="Due date" value={dates.dueDate} onChange={(dueDate) => setDates({ ...dates, dueDate })} required />
            <DateInput label="Period from" value={dates.periodStart} onChange={(periodStart) => setDates({ ...dates, periodStart })} />
            <DateInput label="Period to" value={dates.periodEnd} onChange={(periodEnd) => setDates({ ...dates, periodEnd })} />
          </div>
          <div>
            <label className="label" htmlFor="statement-note">Note (optional)</label>
            <input id="statement-note" className="input" value={note} onChange={(e) => setNote(e.target.value)} />
          </div>
          {draft.file ? (
            <div className="flex items-center justify-between gap-2 card-quiet p-3">
              <span className="text-sm truncate">{draft.file.name}</span>
              <button type="button" className="btn-ghost text-xs shrink-0" onClick={() => void view()}>View</button>
            </div>
          ) : null}
          {error ? <p className="text-sm text-error" role="alert">{error}</p> : null}
          <div className="flex gap-2 pt-2">
            <button type="button" className="btn-ghost flex-1" onClick={onClose}>Cancel</button>
            <button type="submit" className="btn-primary flex-1" disabled={saving}>Add</button>
          </div>
        </form>
      </div>
    </div>
  );
}
