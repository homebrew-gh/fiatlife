import { useEffect, useState } from "react";
import { GOES_TO_LABELS, isSaved, placeOf } from "../../lib/deposits";
import type { DirectDeposit, GoesTo } from "../../lib/salary";
import { usePlaces } from "../../lib/useAccounts";

function emptyDeposit(sortOrder: number, isFirst: boolean): DirectDeposit {
  return {
    id: crypto.randomUUID(),
    accountName: "",
    bankName: "",
    amount: 0,
    isPercentage: false,
    isRemainder: isFirst,
    sortOrder,
  };
}

export function DirectDepositSheet({
  open,
  deposit,
  depositCount,
  onClose,
  onSave,
}: {
  open: boolean;
  deposit: DirectDeposit | null;
  depositCount: number;
  onClose: () => void;
  onSave: (deposit: DirectDeposit) => void;
}) {
  const [draft, setDraft] = useState<DirectDeposit>(() =>
    deposit ?? emptyDeposit(depositCount, depositCount === 0),
  );

  const places = usePlaces();
  // Typing a name that is also an account's shouldn't switch the form under the person.
  const [typed, setTyped] = useState(false);
  const place = placeOf(draft, places);
  const here = typed ? null : places.find((p) => p.id === place.id);

  useEffect(() => {
    if (!open) return;
    setDraft(deposit ?? emptyDeposit(depositCount, depositCount === 0));
    setTyped(deposit == null || placeOf(deposit, places).id == null);
  }, [open, deposit, depositCount, places]);

  if (!open) return null;

  const isNew = deposit == null;

  return (
    <div
      className="modal-overlay fixed inset-0 z-50 flex items-end sm:items-center justify-center p-4"
      role="dialog"
      aria-modal="true"
      aria-labelledby="direct-deposit-title"
      onClick={onClose}
    >
      <div
        className="card w-full max-w-md p-5 max-h-[92vh] overflow-y-auto"
        onClick={(e) => e.stopPropagation()}
      >
        <h2 id="direct-deposit-title" className="page-title text-xl">
          {isNew ? "Add direct deposit" : "Edit direct deposit"}
        </h2>
        <p className="text-muted text-sm mt-1">
          Each paycheck you log starts with this split. You can change it on the paycheck.
        </p>

        <div className="mt-4 space-y-3">
          <div>
            <label className="label" htmlFor="deposit-place">Goes to</label>
            <select
              id="deposit-place"
              className="input"
              value={here?.id ?? ""}
              onChange={(e) => {
                const p = places.find((x) => x.id === e.target.value);
                setDraft((d) => (p ? { ...d, accountId: p.id, accountName: p.name, goesTo: p.goesTo } : { ...d, accountId: undefined, accountName: here ? "" : d.accountName, goesTo: place.goesTo }));
                setTyped(!p);
              }}
              autoFocus
            >
              {places.map((p) => <option key={p.id} value={p.id}>{p.name} ({GOES_TO_LABELS[p.goesTo].toLowerCase()})</option>)}
              <option value="">An account that isn&apos;t in FiatLife</option>
            </select>
          </div>
          {here ? null : (
            <div className="grid grid-cols-2 gap-2">
              <div>
                <label className="label" htmlFor="deposit-account-name">Name</label>
                <input id="deposit-account-name" className="input" value={draft.accountName} onChange={(e) => setDraft((d) => ({ ...d, accountName: e.target.value }))} placeholder="e.g. River" />
              </div>
              <div>
                <label className="label" htmlFor="deposit-kind">What it is</label>
                <select id="deposit-kind" className="input" value={place.goesTo} onChange={(e) => setDraft((d) => ({ ...d, goesTo: e.target.value as GoesTo }))}>
                  {(Object.keys(GOES_TO_LABELS) as GoesTo[]).map((k) => <option key={k} value={k}>{GOES_TO_LABELS[k]}</option>)}
                </select>
              </div>
            </div>
          )}
          <div>
            <label className="label" htmlFor="deposit-bank">Bank name on your paystub (optional)</label>
            <input id="deposit-bank" className="input" value={draft.bankName ?? ""} onChange={(e) => setDraft((d) => ({ ...d, bankName: e.target.value }))} />
            <p className="text-xs text-muted mt-1">Fill this in if your paystub shows a different name, such as the bank River uses. An agent&apos;s paychecks are matched by it.</p>
          </div>
          {isSaved(place.goesTo) ? <p className="text-xs text-muted">Counts as saved in your budget, and never as money in checking.</p> : null}

          <label className="flex items-center gap-2 text-sm text-muted">
            <input
              type="checkbox"
              checked={draft.isRemainder}
              onChange={(e) =>
                setDraft((d) => ({ ...d, isRemainder: e.target.checked }))
              }
            />
            Remainder account (gets whatever is left)
          </label>

          {!draft.isRemainder ? (
            <div className="grid grid-cols-2 gap-2">
              <div>
                <label className="label">Amount</label>
                <DecimalInput
                  className="input money"
                  value={draft.amount}
                  onChange={(amount) => setDraft((d) => ({ ...d, amount }))}
                />
              </div>
              <label className="flex items-end gap-2 text-sm text-muted pb-2">
                <input
                  type="checkbox"
                  checked={draft.isPercentage}
                  onChange={(e) =>
                    setDraft((d) => ({
                      ...d,
                      isPercentage: e.target.checked,
                    }))
                  }
                />
                % of net
              </label>
            </div>
          ) : null}
        </div>

        <div className="mt-6 flex gap-2 justify-end">
          <button type="button" className="btn-ghost" onClick={onClose}>
            Cancel
          </button>
          <button
            type="button"
            className="btn-primary"
            disabled={!here && !draft.accountName.trim()}
            onClick={() => onSave({ ...draft, bankName: (draft.bankName ?? "").trim(), accountName: here?.name ?? draft.accountName.trim(), goesTo: place.goesTo, accountId: here?.id })}
          >
            Save
          </button>
        </div>
      </div>
    </div>
  );
}

function decimalDisplayValue(n: number): string {
  return n === 0 ? "" : String(n);
}

function DecimalInput({
  value,
  onChange,
  className,
}: {
  value: number;
  onChange: (n: number) => void;
  className?: string;
}) {
  const [text, setText] = useState(() => decimalDisplayValue(value));

  useEffect(() => {
    setText((prev) => {
      const parsed = Number.parseFloat(prev);
      if (prev !== "" && prev !== "." && Number.isFinite(parsed) && parsed === value) {
        return prev;
      }
      return decimalDisplayValue(value);
    });
  }, [value]);

  return (
    <input
      className={className}
      inputMode="decimal"
      value={text}
      onChange={(e) => {
        const raw = e.target.value;
        if (raw !== "" && !/^\d*\.?\d*$/.test(raw)) return;
        setText(raw);
        if (raw === "" || raw === ".") {
          onChange(0);
          return;
        }
        const n = Number.parseFloat(raw);
        if (Number.isFinite(n)) onChange(n);
      }}
      onBlur={() => {
        const n = Number.parseFloat(text);
        setText(Number.isFinite(n) ? String(n) : "");
        if (Number.isFinite(n)) onChange(n);
        else onChange(0);
      }}
    />
  );
}
