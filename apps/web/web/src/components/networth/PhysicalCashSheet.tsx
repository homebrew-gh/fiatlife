import { useEffect, useState } from "react";
import { formatUsd } from "../../lib/format";
import { parseUsdAmount, type PhysicalCash } from "../../lib/physicalCash";

export function PhysicalCashSheet({
  open,
  holding,
  onClose,
  onSave,
  onDelete,
  saving,
}: {
  open: boolean;
  holding: PhysicalCash | null;
  onClose: () => void;
  onSave: (values: { name: string; amount: number; notes: string }) => Promise<void>;
  onDelete?: () => Promise<void>;
  saving: boolean;
}) {
  const [name, setName] = useState("");
  const [amount, setAmount] = useState("");
  const [notes, setNotes] = useState("");
  const [error, setError] = useState<string | null>(null);
  const [confirmDelete, setConfirmDelete] = useState(false);

  useEffect(() => {
    if (!open) return;
    setName(holding?.name ?? "");
    setAmount(holding?.id ? holding.amount.toFixed(2) : "");
    setNotes(holding?.notes ?? "");
    setError(null);
    setConfirmDelete(false);
  }, [open, holding]);

  if (!open) return null;

  const isEdit = Boolean(holding?.id);
  const parsed = parseUsdAmount(amount);

  const onSubmit = async (e: React.FormEvent) => {
    e.preventDefault();
    setError(null);
    if (!name.trim()) {
      setError("Name is required.");
      return;
    }
    if (parsed == null) {
      setError("Enter a dollar amount with up to 2 decimal places.");
      return;
    }
    try {
      await onSave({ name: name.trim(), amount: parsed, notes: notes.trim() });
      onClose();
    } catch {
      setError("Could not save physical cash.");
    }
  };

  const onConfirmDelete = async () => {
    if (!onDelete) return;
    setError(null);
    try {
      await onDelete();
      onClose();
    } catch {
      setError("Could not delete physical cash.");
    }
  };

  return (
    <div
      className="modal-overlay fixed inset-0 z-50 flex items-end sm:items-center justify-center p-4"
      role="dialog"
      aria-modal="true"
      aria-labelledby="physical-cash-sheet-title"
    >
      <div className="card w-full max-w-md p-5">
        <h2 id="physical-cash-sheet-title" className="page-title text-xl">
          {isEdit ? "Update physical cash" : "Add physical cash"}
        </h2>
        <p className="text-sm text-muted mt-1">
          Cash you hold yourself. Counted in net worth under Cash. Your
          emergency-fund goal stays a savings target and is not added again.
        </p>
        <form className="mt-4 space-y-4" onSubmit={onSubmit}>
          <div>
            <label className="label" htmlFor="physical-cash-name">
              Name
            </label>
            <input
              id="physical-cash-name"
              className="input"
              value={name}
              onChange={(e) => setName(e.target.value)}
              placeholder="e.g. Safe"
              autoFocus={!isEdit}
            />
          </div>
          <div>
            <label className="label" htmlFor="physical-cash-amount">
              Amount (USD)
            </label>
            <input
              id="physical-cash-amount"
              className="input font-mono"
              inputMode="decimal"
              value={amount}
              onChange={(e) => setAmount(e.target.value)}
              placeholder="0.00"
              autoFocus={isEdit}
            />
            {parsed != null ? (
              <p className="text-xs text-muted mt-1">{formatUsd(parsed)}</p>
            ) : null}
          </div>
          <div>
            <label className="label" htmlFor="physical-cash-notes">
              Notes
            </label>
            <input
              id="physical-cash-notes"
              className="input"
              value={notes}
              onChange={(e) => setNotes(e.target.value)}
              placeholder="Optional"
            />
          </div>
          {error ? (
            <p className="text-sm text-error" role="alert">
              {error}
            </p>
          ) : null}
          {isEdit && onDelete ? (
            confirmDelete ? (
              <div className="card-quiet p-3 space-y-2">
                <p className="text-sm">Delete &ldquo;{holding?.name}&rdquo;?</p>
                <div className="flex gap-2">
                  <button
                    type="button"
                    className="btn-ghost flex-1 text-sm"
                    onClick={() => setConfirmDelete(false)}
                    disabled={saving}
                  >
                    Cancel
                  </button>
                  <button
                    type="button"
                    className="btn-ghost flex-1 text-sm text-error"
                    onClick={() => void onConfirmDelete()}
                    disabled={saving}
                  >
                    {saving ? "Deleting…" : "Delete"}
                  </button>
                </div>
              </div>
            ) : (
              <button
                type="button"
                className="btn-ghost text-sm text-error"
                onClick={() => setConfirmDelete(true)}
                disabled={saving}
              >
                Delete
              </button>
            )
          ) : null}
          <div className="flex gap-2 pt-2">
            <button
              type="button"
              className="btn-ghost flex-1"
              onClick={onClose}
              disabled={saving}
            >
              Cancel
            </button>
            <button
              type="submit"
              className="btn-primary flex-1"
              disabled={saving || !name.trim() || parsed == null}
            >
              {saving ? "Saving…" : "Save"}
            </button>
          </div>
        </form>
      </div>
    </div>
  );
}
