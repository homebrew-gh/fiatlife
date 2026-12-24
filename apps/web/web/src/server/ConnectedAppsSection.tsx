/** Connecting CypherLog, a key each way, each made in one app and pasted into the other; and NoMoXcel. */
import { useCallback, useEffect, useState } from "react";
import { connect, connection, disconnect, makeKey, removeKey, type Connection } from "../lib/cypherlog";
import { ActionForm, Field } from "./forms";
import { NomoxcelConnection } from "./NomoxcelConnection";

const SAYS: Record<Connection["status"], string> = {
  ok: "Connected. You can link a payment to a business or project from Spending.",
  not_connected: "",
  refused: "CypherLog no longer accepts this key. Remove it, then paste a new one.",
  unavailable: "The key is saved, but CypherLog isn't answering right now.",
};

export function ConnectedAppsSection() {
  const [state, setState] = useState<Connection | null>(null);
  const [key, setKey] = useState("");
  const [made, setMade] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);

  const load = useCallback(async () => {
    setState(await connection());
    setError(null);
  }, []);
  useEffect(() => {
    load().catch((e: Error) => setError(e.message));
  }, [load]);
  const act = (run: Promise<unknown>) => void run.then(load).catch((e: Error) => setError(e.message));

  return (
    <section className="card p-5 space-y-5" aria-labelledby="connected-apps">
      <div>
        <h2 id="connected-apps" className="font-medium text-body">Connected apps</h2>
        <p className="text-sm text-muted mt-1">
          With CypherLog connected, you can link a payment to one of its businesses or projects, and see those payments on its pages. Each person connects their own, and sees only what they could already see here.
        </p>
      </div>
      {error ? <p className="text-sm text-error" role="alert">{error}</p> : null}
      {state && !state.installed ? <p className="text-sm">This server doesn&apos;t know where CypherLog is. Install CypherLog on the same StartOS server, then restart FiatLife.</p> : null}
      {state && (state.installed || state.theirKey || state.ourKeys.length > 0) ? (
        <>
          <div className="space-y-3">
            <h3 className="text-sm font-medium">1. Let FiatLife see CypherLog&apos;s names</h3>
            {state.theirKey ? (
              <div className="flex flex-wrap items-center justify-between gap-3 text-sm">
                <p className="flex-1 min-w-[12rem]">{SAYS[state.status]}</p>
                <button type="button" className="btn-ghost text-xs py-1" aria-label="Remove CypherLog's key" onClick={() => act(disconnect(state.theirKey!))}>Remove</button>
              </div>
            ) : state.installed ? (
              <ActionForm
                label="Connect"
                busyLabel="Connecting…"
                disabled={!key.trim()}
                run={async () => {
                  const status = await connect(key);
                  if (status === "refused") throw new Error("CypherLog didn't accept that key. Make a new one there and paste all of it.");
                  setKey("");
                  await load();
                }}
              >
                <Field id="cypherlog-key" label="Key from CypherLog" hint="In CypherLog, open Settings, then Connected apps, and make a key for FiatLife.">
                  <input id="cypherlog-key" type="password" className="input font-mono" value={key} onChange={(e) => setKey(e.target.value)} autoComplete="off" spellCheck={false} />
                </Field>
              </ActionForm>
            ) : null}
          </div>
          <div className="space-y-3">
            <h3 className="text-sm font-medium">2. Let CypherLog show linked payments</h3>
            <p className="text-sm text-muted">This key reads the date, payee and amount of payments that are linked, as far as you can see them. It can&apos;t read anything else, and removing it stops that at once.</p>
            {state.ourKeys.length ? (
              <ul className="divide-y divide-outline rounded-lg border border-outline text-sm">
                {state.ourKeys.map((k) => (
                  <li key={k.id} className="flex items-center justify-between gap-3 px-4 py-3">
                    <span className="min-w-0">
                      <span className="block truncate">{k.label}</span>
                      <span className="block text-xs text-muted">{k.lastUsed ? `Last used ${new Date(k.lastUsed).toLocaleDateString("en-US", { month: "short", day: "numeric", year: "numeric" })}` : "Not used yet"}</span>
                    </span>
                    <button type="button" className="btn-ghost text-xs py-1 shrink-0" aria-label={`Remove the key ${k.label}`} onClick={() => { setMade(null); act(removeKey(k.id)); }}>Remove</button>
                  </li>
                ))}
              </ul>
            ) : null}
            {made ? (
              <div className="notice-panel p-3 text-sm space-y-2">
                <p>Copy the key now. It won&apos;t be shown again. In CypherLog, open Settings, then Connected apps, and paste it there.</p>
                <p className="font-mono text-xs break-all select-all">{made}</p>
              </div>
            ) : (
              <button type="button" className="btn-ghost text-sm" onClick={() => act(makeKey().then(setMade))}>{state.ourKeys.length ? "Make another key" : "Make a key for CypherLog"}</button>
            )}
          </div>
        </>
      ) : null}
      <NomoxcelConnection />
    </section>
  );
}
