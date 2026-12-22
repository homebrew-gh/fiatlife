import { useEffect, useState } from "react";
import { Panel } from "../ui";
import { useBillsData } from "../../lib/billsData";
import { formatUsd } from "../../lib/format";
import { categorize, HIDDEN, saveRule, setBill, split, SPLIT, type Part, type Txn } from "../../lib/transactions";
import { CategorySelect } from "./CategorySelect";
import { LinkSection } from "./LinkSection";

/** Names that stand for many different payees, where one rule would sort them all alike. */
const MANY = /^(check|zelle|venmo|cash app|paypal|atm|withdrawal|deposit|transfer|online|ach)\b/;

const SAYS: Record<string, string> = { person: "You or someone in your household chose this.", rule: "A merchant rule set this.", agent: "Your agent set this.", match: "FiatLife worked this out." };

/** One transaction: its category, a rule for its merchant, its parts, and the bill it paid. */
export function TransactionPanel({ txn, alike, cypherlog, onSaved, onClose }: { txn: Txn; /** Whether CypherLog is connected, so its businesses and projects can be linked. */ cypherlog: boolean; /** Others from the same merchant in the list. */ alike: Txn[]; /** `next`: move on to the next one that needs a look. */ onSaved: (next: boolean) => void; onClose: () => void }) {
  const { bills, reload: reloadBills } = useBillsData();
  const [category, setCategory] = useState("");
  const [always, setAlways] = useState(false);
  const [parts, setParts] = useState<{ category: string; amount: string }[] | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    setCategory(txn.category && txn.category !== SPLIT ? txn.category : "");
    setAlways(txn.category == null && !MANY.test(txn.merchant));
    setParts(txn.splits?.map((p) => ({ category: p.category, amount: p.amount.toFixed(2) })) ?? null);
    setError(null);
  }, [txn]);

  const act = async (run: () => Promise<unknown>, next = false) => {
    setBusy(true);
    setError(null);
    try {
      await run();
      onSaved(next);
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    } finally {
      setBusy(false);
    }
  };

  const save = () =>
    act(async () => {
      if (always) await saveRule(txn.merchant, category);
      // A rule leaves alone what a person chose, so this one is set too.
      if (!always || txn.source === "person") await categorize([txn.id], category);
    }, true);

  const whole = Math.abs(txn.amount);
  const cents = (parts ?? []).map((p) => Math.round(Number(p.amount) * 100));
  const left = Math.round(whole * 100) - cents.reduce((a, b) => a + (b || 0), 0);
  const ready = parts != null && left === 0 && cents.every((c) => c > 0) && parts.every((p) => p.category);
  const saveParts = () => act(() => split(txn.id, parts!.map((p): Part => ({ category: p.category, amount: Number(p.amount) }))), true);
  const change = (i: number, to: Partial<{ category: string; amount: string }>) => setParts(parts!.map((p, k) => (k === i ? { ...p, ...to } : p)));

  const bill = txn.billId ? bills.find((b) => b.bill.id === txn.billId)?.bill : null;
  const toBill = (id: string | null) => act(async () => { await setBill(txn.id, id); await reloadBills(); });
  const total = alike.reduce((s, t) => s - t.amount, 0);

  return (
    <Panel
      title={txn.name}
      note={`${new Date(`${txn.date}T00:00`).toLocaleDateString("en-US", { month: "short", day: "numeric", year: "numeric" })}, ${txn.accountName}${txn.pending ? ", pending" : ""}`}
      right={<span className="font-mono font-semibold tabular-nums">{formatUsd(txn.amount)}</span>}
    >
      {txn.description && txn.description !== txn.name ? <p className="text-sm text-muted break-words">{txn.description}</p> : null}

      {txn.suggestedBill ? (
        <div className="notice-panel p-3 space-y-2 text-sm">
          <p>This looks like your {txn.suggestedBill.name} payment.</p>
          <div className="flex flex-wrap gap-2">
            <button type="button" className="btn-primary text-sm py-1.5" disabled={busy} onClick={() => void toBill(txn.suggestedBill!.id)}>Mark the bill paid</button>
            <button type="button" className="btn-ghost text-sm py-1.5" disabled={busy} onClick={() => void toBill(null)}>It isn't</button>
          </div>
        </div>
      ) : null}
      {bill ? (
        <p className="text-sm">
          Paid your {bill.name} bill.{" "}
          <button type="button" className="text-accent hover:underline" disabled={busy} onClick={() => void toBill(null)}>It didn't</button>
        </p>
      ) : null}

      {parts ? (
        <div className="space-y-2">
          {parts.map((p, i) => (
            <div key={i} className="flex gap-2">
              <CategorySelect label={`Category of part ${i + 1}`} value={p.category} onChange={(c) => change(i, { category: c })} className="input flex-1 min-w-0" />
              <input aria-label={`Amount of part ${i + 1}`} className="input w-24 text-right font-mono" inputMode="decimal" value={p.amount} onChange={(e) => change(i, { amount: e.target.value })} />
            </div>
          ))}
          <p className={left === 0 ? "text-sm text-muted" : "text-sm text-error"}>{left === 0 ? "The parts add up." : left > 0 ? `${formatUsd(left / 100)} still to place.` : `${formatUsd(-left / 100)} too much.`}</p>
          <div className="flex flex-wrap gap-2">
            <button type="button" className="btn-primary text-sm" disabled={busy || !ready} onClick={() => void saveParts()}>Save parts</button>
            <button type="button" className="btn-ghost text-sm" onClick={() => setParts([...parts, { category: "", amount: left > 0 ? (left / 100).toFixed(2) : "" }])}>Add a part</button>
            <button type="button" className="btn-ghost text-sm" disabled={busy} onClick={() => (txn.splits ? void act(() => split(txn.id, [])) : setParts(null))}>Don't split</button>
          </div>
        </div>
      ) : (
        <>
          <div>
            <label className="label" htmlFor="txn-category">Category</label>
            <CategorySelect id="txn-category" value={category} onChange={setCategory} />
            {txn.source ? <p className="text-xs text-muted mt-1">{SAYS[txn.source]}</p> : null}
          </div>
          {txn.merchant ? (
            <label className="flex items-start gap-2.5 text-sm">
              <input type="checkbox" className="mt-0.5 h-4 w-4" checked={always} onChange={(e) => setAlways(e.target.checked)} />
              <span>Always use this for &ldquo;{txn.merchant}&rdquo;</span>
            </label>
          ) : null}
          {alike.length > 1 ? <p className="text-sm text-muted">{alike.length} from here in these dates, {formatUsd(Math.abs(total))} in all.</p> : null}
          <div className="flex flex-wrap gap-2">
            <button type="button" className="btn-primary text-sm" disabled={busy || !category} onClick={() => void save()}>{busy ? "Saving…" : "Save and next"}</button>
            <button type="button" className="btn-ghost text-sm" disabled={busy} onClick={() => setParts([{ category, amount: "" }, { category: "", amount: "" }])}>Split</button>
            {txn.category !== HIDDEN ? <button type="button" className="btn-ghost text-sm" disabled={busy} onClick={() => void act(() => categorize([txn.id], HIDDEN), true)}>Leave out</button> : null}
            <button type="button" className="btn-ghost text-sm" onClick={onClose}>Close</button>
          </div>
        </>
      )}
      {error ? <p className="text-sm text-error" role="alert">{error}</p> : null}
      <LinkSection txn={txn} connected={cypherlog} onChanged={() => onSaved(false)} />
    </Panel>
  );
}
