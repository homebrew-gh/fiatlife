import { useEffect, useState } from "react";
import clsx from "clsx";
import { canLink, findTargets, KIND, linkAlways, setLink, type PeerStatus, type Role, type Target } from "../../lib/cypherlog";
import type { Txn, TxnLink } from "../../lib/transactions";

const ROLES: { role: Role; label: string; pick: string; find: string }[] = [
  { role: "business", label: "Business", pick: "Link a business", find: "Find a business" },
  { role: "project", label: "Project", pick: "Link a project", find: "Find a project" },
];

const NONE_THERE: Record<Exclude<PeerStatus, "ok">, string> = {
  not_connected: "CypherLog isn't connected. Connect it in Settings.",
  refused: "CypherLog no longer accepts the key. Connect it again in Settings.",
  unavailable: "CypherLog isn't answering right now.",
};

/** The home record a payment belongs to, in CypherLog. Shown once CypherLog is connected, or while a link stands. */
export function LinkSection({ txn, connected, onChanged }: { txn: Txn; connected: boolean; onChanged: () => void }) {
  const [picking, setPicking] = useState<Role | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  useEffect(() => {
    setPicking(null);
    setError(null);
  }, [txn.id]);

  const offer = connected && canLink(txn);
  const rows = ROLES.filter((r) => offer || txn.links[r.role]);
  if (rows.length === 0) return null;

  const act = async (run: () => Promise<unknown>) => {
    setBusy(true);
    setError(null);
    try {
      await run();
      setPicking(null);
      onChanged();
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    } finally {
      setBusy(false);
    }
  };

  return (
    <section className="space-y-3 border-t border-outline pt-4" aria-label="CypherLog">
      <h3 className="text-sm font-medium">In CypherLog</h3>
      {rows.map(({ role, label, pick, find }) => {
        const link = txn.links[role];
        return (
          <div key={role} className="space-y-2 text-sm">
            <div className="flex flex-wrap items-baseline gap-x-3 gap-y-1">
              <span className="text-muted w-16">{label}</span>
              {link ? <Linked link={link} role={role} /> : null}
              {offer && picking !== role ? (
                <button type="button" className="text-accent hover:underline" disabled={busy} onClick={() => setPicking(role)}>{link ? "Change" : pick}</button>
              ) : null}
              {link ? (
                <button type="button" className="text-accent hover:underline" disabled={busy} aria-label={`Remove the ${role}`} onClick={() => void act(() => setLink(txn.id, role, null))}>Remove</button>
              ) : null}
            </div>
            {picking === role ? (
              <Picker
                txn={txn}
                role={role}
                find={find}
                busy={busy}
                onPick={(t, always) => void act(() => (always ? linkAlways(txn, t.ref) : setLink(txn.id, role, t.ref)))}
                onClose={() => setPicking(null)}
              />
            ) : null}
          </div>
        );
      })}
      {error ? <p className="text-sm text-error" role="alert">{error}</p> : null}
    </section>
  );
}

function Linked({ link, role }: { link: TxnLink; role: Role }) {
  if (link.name == null) return <span className="text-muted">A {role} whose name isn&apos;t available</span>;
  return (
    <span className="min-w-0">
      {link.url ? <a href={link.url} target="_blank" rel="noreferrer" className="font-medium underline">{link.name}</a> : <span className="font-medium">{link.name}</span>}
      {link.automatic ? <span className="text-muted"> (linked automatically)</span> : null}
    </span>
  );
}

function Picker({ txn, role, find, busy, onPick, onClose }: { txn: Txn; role: Role; find: string; busy: boolean; onPick: (t: Target, always: boolean) => void; onClose: () => void }) {
  const [text, setText] = useState("");
  const [got, setGot] = useState<{ status: PeerStatus; list: Target[] } | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [chosen, setChosen] = useState<Target | null>(null);
  const [always, setAlways] = useState(false);

  useEffect(() => {
    let live = true;
    const wait = setTimeout(() => {
      findTargets(KIND[role], text).then(
        (g) => {
          if (!live) return;
          setGot(g);
          setError(null);
        },
        (e: Error) => live && setError(e.message),
      );
    }, text ? 200 : 0);
    return () => {
      live = false;
      clearTimeout(wait);
    };
  }, [role, text]);

  const list = got?.list ?? [];
  return (
    <div className="space-y-3 rounded-lg border border-outline p-3">
      <input type="search" autoFocus className="input" aria-label={find} placeholder={find} value={text} onChange={(e) => setText(e.target.value)} />
      {got == null && !error ? <p className="text-muted">Loading…</p> : null}
      {got && got.status !== "ok" ? <p>{NONE_THERE[got.status]}</p> : null}
      {got?.status === "ok" && list.length === 0 ? <p className="text-muted">{text.trim() ? "Nothing by that name." : `CypherLog has no ${role === "business" ? "businesses" : "projects"} yet. Add one there first.`}</p> : null}
      {error ? <p className="text-error" role="alert">{error}</p> : null}
      {list.length ? (
        <ul className="max-h-56 overflow-y-auto" role="radiogroup" aria-label={role === "business" ? "Businesses" : "Projects"}>
          {list.map((t) => {
            // Everyone who sees this account would see the link.
            const hidden = txn.accountShared && !t.shared;
            return (
              <li key={t.ref}>
                <label className={clsx("flex items-start gap-2.5 rounded-md px-2 py-1.5", hidden ? "opacity-60" : "cursor-pointer hover:bg-surfaceVariant")}>
                  <input type="radio" name={`link-${role}`} className="mt-1" disabled={hidden} checked={chosen?.ref === t.ref} onChange={() => setChosen(t)} />
                  <span className="min-w-0">
                    <span className="block truncate">{t.name}</span>
                    {hidden ? <span className="block text-xs text-muted">Private in CypherLog, and this account is shared</span> : t.detail ? <span className="block truncate text-xs text-muted">{t.detail}</span> : null}
                  </span>
                </label>
              </li>
            );
          })}
        </ul>
      ) : null}
      {role === "business" && txn.merchant && list.length ? (
        <label className="flex items-start gap-2.5">
          <input type="checkbox" className="mt-0.5 h-4 w-4" checked={always} onChange={(e) => setAlways(e.target.checked)} />
          <span>Always link &ldquo;{txn.merchant}&rdquo; payments to this business, past ones too</span>
        </label>
      ) : null}
      <div className="flex flex-wrap gap-2">
        <button type="button" className="btn-primary text-sm py-1.5" disabled={busy || !chosen} onClick={() => chosen && onPick(chosen, role === "business" && always)}>{busy ? "Linking…" : "Link"}</button>
        <button type="button" className="btn-ghost text-sm py-1.5" onClick={onClose}>Cancel</button>
      </div>
    </div>
  );
}
