import { useState } from "react";
import { GOES_TO_LABELS, placeOf, takeRest, unassigned, usualDeposits, type Place } from "../../lib/deposits";
import { formatUsd } from "../../lib/format";
import type { DirectDeposit, GoesTo, PaycheckDeposit } from "../../lib/salary";

/** `usual` follows the split in Pay setup; null is a paycheck that doesn't say. `rest` gets what the others leave. */
export type Split = "usual" | null | { list: PaycheckDeposit[]; rest?: string };

export function depositsFrom(split: Split, usual: DirectDeposit[], net: number): PaycheckDeposit[] {
  if (split === null) return [];
  return split === "usual" ? usualDeposits(usual, net) : takeRest(split.list, split.rest, net);
}

/** A recorded split, with the usual remainder still taking what is left when it did before. */
export function openSplit(list: PaycheckDeposit[], usual: DirectDeposit[], net: number): Split {
  const rest = usual.find((d) => d.isRemainder)?.id;
  return { list, rest: list.some((d) => d.id === rest) && Math.abs(unassigned(list, net)) < 0.005 ? rest : undefined };
}

type Choice = { value: string; name: string; goesTo: GoesTo; accountId?: string };

/** Where one paycheck's net pay went. */
export function DepositSplit({ split, usual, places, net, onChange }: { split: Split; usual: DirectDeposit[]; places: Place[]; net: number; onChange: (s: Split) => void }) {
  const list = depositsFrom(split, usual, net);
  const rest = split === "usual" ? usual.find((d) => d.isRemainder)?.id : split?.rest;
  const left = list.length > 0 ? unassigned(list, net) : 0;

  const valueOf = (d: Parameters<typeof placeOf>[0]) => {
    const p = placeOf(d, places);
    return p.id ?? `${p.goesTo}:${p.name}`;
  };
  const choices = new Map<string, Choice>();
  for (const d of [...usual, ...list]) {
    const p = placeOf(d, places);
    choices.set(valueOf(d), { value: valueOf(d), name: p.name, goesTo: p.goesTo, accountId: p.id ?? undefined });
  }
  for (const p of places) choices.set(p.id, { value: p.id, name: p.name, goesTo: p.goesTo, accountId: p.id });

  const update = (id: string, patch: Partial<PaycheckDeposit>) => onChange({ list: list.map((d) => (d.id === id ? { ...d, ...patch } : d)), rest: "amount" in patch && id === rest ? undefined : rest });
  const add = () => {
    const taken = new Set(list.map(valueOf));
    const c = [...choices.values()].find((x) => !taken.has(x.value));
    if (c) onChange({ list: [...list, { id: crypto.randomUUID(), accountName: c.name, goesTo: c.goesTo, accountId: c.accountId, amount: Math.max(0, left || (list.length === 0 ? net : 0)) }], rest });
  };

  return (
    <section className="space-y-2">
      <div className="flex items-center justify-between gap-2">
        <h3 className="text-sm font-medium text-heading">Where it was deposited</h3>
        <div className="flex items-center gap-2">
          {split !== "usual" && usual.length > 0 ? (
            <button type="button" className="btn-ghost text-xs py-1" onClick={() => onChange("usual")}>Use your usual split</button>
          ) : null}
          {choices.size > list.length ? <button type="button" className="btn-ghost text-xs py-1" onClick={add}>+ Add</button> : null}
        </div>
      </div>
      {list.length === 0 ? (
        <p className="text-xs text-muted">{usual.length > 0 ? "Not recorded." : "Not recorded. Add your usual split once in Pay setup and it fills in here."}</p>
      ) : (
        <ul className="space-y-2">
          {list.map((d) => (
            <li key={d.id} className="flex items-center gap-2">
              <select
                className="input flex-1 text-sm py-1.5 min-w-0"
                aria-label="Deposited to"
                value={valueOf(d)}
                onChange={(e) => {
                  const c = choices.get(e.target.value);
                  if (c) update(d.id, { accountName: c.name, goesTo: c.goesTo, accountId: c.accountId });
                }}
              >
                {[...choices.values()].map((c) => <option key={c.value} value={c.value}>{c.name} ({GOES_TO_LABELS[c.goesTo].toLowerCase()})</option>)}
              </select>
              <AmountInput value={d.amount} label={`Amount to ${d.accountName}`} onChange={(amount) => update(d.id, { amount })} />
              <button type="button" className="btn-ghost text-xs text-error px-1" aria-label={`Remove ${d.accountName}`} onClick={() => onChange({ list: list.filter((x) => x.id !== d.id), rest: d.id === rest ? undefined : rest })}>✕</button>
            </li>
          ))}
        </ul>
      )}
      {left > 0.004 ? <p className="text-xs text-warn">{formatUsd(left)} of your take-home isn&apos;t in a deposit yet.</p> : null}
      {left < -0.004 ? <p className="text-xs text-error">The deposits come to {formatUsd(-left)} more than your take-home.</p> : null}
    </section>
  );
}

/** Shows the amount as it follows the others, except while it is being typed. */
function AmountInput({ value, label, onChange }: { value: number; label: string; onChange: (n: number) => void }) {
  const [typing, setTyping] = useState<string | null>(null);
  return (
    <input
      className="input money w-28 text-sm py-1.5 text-right"
      inputMode="decimal"
      aria-label={label}
      value={typing ?? value.toFixed(2)}
      onChange={(e) => {
        if (!/^\d*\.?\d{0,2}$/.test(e.target.value)) return;
        setTyping(e.target.value);
        onChange(Number.parseFloat(e.target.value) || 0);
      }}
      onBlur={() => setTyping(null)}
    />
  );
}
