import { useEffect, useState } from "react";
import type { Bill } from "../../lib/bill";
import { formatUsd } from "../../lib/format";
import { INCOME, TRANSFER, type Txn } from "../../lib/transactions";

/** The bill a charge paid, or may have: yes, no, another one, and its new price. */
export function BillQuestion({ txn, bills, busy, onBill, onPrice }: { txn: Txn; bills: Bill[]; busy: boolean; onBill: (id: string | null) => void; onPrice: (update: boolean) => void }) {
  const [picking, setPicking] = useState(false);
  useEffect(() => setPicking(false), [txn]);
  const ask = txn.suggestedBill;
  const bill = txn.billId ? bills.find((b) => b.id === txn.billId) : null;
  const paid = Math.abs(txn.amount);

  if (txn.billId) {
    const name = bill?.name ?? "a";
    return (
      <>
        <p className="text-sm">
          {txn.billAuto ? `Marked your ${name} bill paid automatically.` : `Paid your ${name} bill.`}
          {txn.marksNext && !txn.billAuto ? " The next charges like this will mark it paid automatically." : ""}{" "}
          <button type="button" className="text-accent hover:underline" disabled={busy} onClick={() => onBill(null)}>{txn.billAuto ? "Undo" : "It didn't"}</button>
        </p>
        {txn.oldPrice != null ? (
          <div className="notice-panel p-3 space-y-2 text-sm">
            <p>This was {formatUsd(paid)}, but the bill says {formatUsd(txn.oldPrice)}. Is {formatUsd(paid)} the new price?</p>
            <div className="flex flex-wrap gap-2">
              <button type="button" className="btn-primary text-sm py-1.5" disabled={busy} onClick={() => onPrice(true)}>Update the bill</button>
              <button type="button" className="btn-ghost text-sm py-1.5" disabled={busy} onClick={() => onPrice(false)}>Keep {formatUsd(txn.oldPrice)}</button>
            </div>
          </div>
        ) : null}
      </>
    );
  }
  if (txn.amount >= 0) return null;

  const picker = (
    <select aria-label="The bill it paid" className="input" value="" disabled={busy} onChange={(e) => e.target.value && onBill(e.target.value)}>
      <option value="">Pick the bill it paid</option>
      {bills.filter((b) => !b.isCancelled).sort((a, b) => a.name.localeCompare(b.name)).map((b) => <option key={b.id} value={b.id}>{b.name}{b.amount > 0 ? `, ${formatUsd(b.amount)}` : ""}</option>)}
    </select>
  );
  if (!ask) {
    if (txn.category === TRANSFER || txn.category === INCOME) return null;
    return picking ? picker : <button type="button" className="self-start text-sm text-accent hover:underline" onClick={() => setPicking(true)}>It paid a bill</button>;
  }
  const other = Math.abs(ask.amount - paid) * 10 > ask.amount;
  return (
    <div className="notice-panel p-3 space-y-2 text-sm">
      <p>
        {ask.others.length ? "This could be the payment of more than one bill. Which did it pay?" : `This looks like your ${ask.name} payment${other && ask.amount > 0 ? `, but that bill is ${formatUsd(ask.amount)}` : ""}.`}
      </p>
      <div className="flex flex-wrap gap-2">
        {ask.others.length ? (
          [ask, ...ask.others].map((b) => <button key={b.id} type="button" className="btn-primary text-sm py-1.5" disabled={busy} onClick={() => onBill(b.id)}>{b.name}</button>)
        ) : (
          <button type="button" className="btn-primary text-sm py-1.5" disabled={busy} onClick={() => onBill(ask.id)}>Mark the bill paid</button>
        )}
        <button type="button" className="btn-ghost text-sm py-1.5" disabled={busy} onClick={() => onBill(null)}>{ask.others.length ? "None of these" : "It isn't"}</button>
        {!picking ? <button type="button" className="btn-ghost text-sm py-1.5" disabled={busy} onClick={() => setPicking(true)}>Another bill</button> : null}
      </div>
      {picking ? picker : null}
    </div>
  );
}
