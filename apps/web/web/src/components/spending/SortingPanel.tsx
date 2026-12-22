import { useEffect, useState } from "react";
import { Link } from "react-router-dom";
import { Panel } from "../ui";
import { deleteRule, listBatches, listRules, saveRule, undoBatch, type Batch, type Rule } from "../../lib/transactions";
import { deleteLinkRule, listLinkRules, type LinkRule } from "../../lib/cypherlog";
import { CategorySelect } from "./CategorySelect";

const when = (utc: string) => new Date(utc).toLocaleString("en-US", { month: "short", day: "numeric", hour: "numeric", minute: "2-digit" });

/** How transactions get sorted without anyone doing it: merchant rules, and what an agent did. */
export function SortingPanels({ fresh, onChanged, className }: { fresh: unknown; onChanged: () => void; className?: string }) {
  const [rules, setRules] = useState<Rule[]>([]);
  const [batches, setBatches] = useState<Batch[]>([]);
  const [links, setLinks] = useState<LinkRule[]>([]);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [merchant, setMerchant] = useState("");
  const [category, setCategory] = useState("");
  const [find, setFind] = useState("");
  const [all, setAll] = useState(false);

  useEffect(() => {
    let live = true;
    Promise.all([listRules(), listBatches(), listLinkRules()]).then(
      ([r, b, l]) => {
        if (!live) return;
        setRules(r);
        setBatches(b);
        setLinks(l);
      },
      (e: Error) => live && setError(e.message),
    );
    return () => {
      live = false;
    };
  }, [fresh]);

  const act = async (run: () => Promise<unknown>) => {
    setBusy(true);
    setError(null);
    try {
      await run();
      onChanged();
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    } finally {
      setBusy(false);
    }
  };
  const matching = rules.filter((r) => r.merchant.includes(find.trim().toLowerCase()));
  const shown = all || find ? matching : matching.slice(0, 8);

  return (
    <>
      <Panel title="Merchant rules" note="Every purchase from a merchant that starts with these words gets the category." className={className}>
        {rules.length > 8 ? <input className="input" aria-label="Find a rule" placeholder="Find a rule" value={find} onChange={(e) => setFind(e.target.value)} /> : null}
        <ul className="divide-y divide-[var(--fl-chart-grid)]">
          {shown.map((r) => (
            <li key={r.id} className="flex flex-wrap items-center gap-x-3 gap-y-1 py-2">
              <span className="flex-1 min-w-[8rem]">
                <span className="font-medium">{r.merchant}</span>
                <span className="block text-xs text-muted">{r.count} sorted{r.made_by.startsWith("agent:") ? `, made by ${r.label ?? "an agent"}` : ""}</span>
              </span>
              <CategorySelect label={`Category for ${r.merchant}`} value={r.category} onChange={(c) => c && void act(() => saveRule(r.merchant, c))} className="input w-44 py-1 text-sm" />
              <button type="button" className="text-sm text-accent hover:underline" disabled={busy} aria-label={`Remove the rule for ${r.merchant}`} onClick={() => void act(() => deleteRule(r.id))}>Remove</button>
            </li>
          ))}
        </ul>
        {shown.length < matching.length ? <button type="button" className="self-start text-sm text-accent hover:underline" onClick={() => setAll(true)}>Show all {matching.length}</button> : null}
        <form
          className="flex flex-wrap gap-2"
          onSubmit={(e) => {
            e.preventDefault();
            void act(async () => { await saveRule(merchant, category); setMerchant(""); setCategory(""); });
          }}
        >
          <input className="input flex-1 min-w-[8rem]" aria-label="Merchant" placeholder="Merchant" value={merchant} onChange={(e) => setMerchant(e.target.value)} />
          <CategorySelect label="Category for the new rule" value={category} onChange={setCategory} className="input w-44" />
          <button type="submit" className="btn-ghost text-sm" disabled={busy || merchant.trim().length < 2 || !category}>Add rule</button>
        </form>
        {error ? <p className="text-sm text-error" role="alert">{error}</p> : null}
      </Panel>

      <Panel title="Sorted by your agent" note="An agent never changes what a person chose or a rule covers." className={className}>
        {batches.length === 0 ? (
          <p className="text-sm text-muted">Nothing yet. Make a key for your agent in <Link to="/app/settings" className="text-accent underline">Settings</Link>, then ask it to sort what's left.</p>
        ) : (
          <ul className="divide-y divide-[var(--fl-chart-grid)]">
            {batches.slice(0, 8).map((b) => (
              <li key={b.id} className="flex items-center gap-3 py-2">
                <span className="flex-1 min-w-0">
                  <span className="font-medium">{b.count} transaction{b.count === 1 ? "" : "s"}</span>
                  <span className="block text-xs text-muted">{b.label ?? "A removed key"}, {when(b.last_utc)}</span>
                </span>
                <button type="button" className="text-sm text-accent hover:underline" disabled={busy} aria-label={`Undo ${b.count} from ${when(b.last_utc)}`} onClick={() => void act(() => undoBatch(b.id))}>Undo</button>
              </li>
            ))}
          </ul>
        )}
      </Panel>

      {links.length ? (
        <Panel title="Always linked to CypherLog" note="Every payment to a merchant that starts with these words belongs to the business, unless you chose otherwise for one." className={className}>
          <ul className="divide-y divide-[var(--fl-chart-grid)]">
            {links.map((r) => (
              <li key={r.id} className="flex items-center gap-3 py-2">
                <span className="flex-1 min-w-0">
                  <span className="font-medium">{r.merchant}</span>
                  <span className="block text-xs text-muted">{r.name ?? "A business whose name isn't available"}, {r.count} linked</span>
                </span>
                <button type="button" className="text-sm text-accent hover:underline" disabled={busy} aria-label={`Stop linking ${r.merchant}`} onClick={() => void act(() => deleteLinkRule(r.id))}>Remove</button>
              </li>
            ))}
          </ul>
        </Panel>
      ) : null}
    </>
  );
}
