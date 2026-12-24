/** Connecting NoMoXcel: one key, made there and pasted here, that reads wallet totals. */
import { useCallback, useEffect, useState } from "react";
import { connectNomoxcel, disconnectNomoxcel, nomoxcelConnection, type NomoxcelConnection as State } from "../lib/nomoxcel";
import { ActionForm, Field } from "./forms";

const SAYS: Record<State["status"], string> = {
  ok: "Connected. Accounts lists the NoMoXcel wallets you can count in your net worth.",
  not_connected: "",
  refused: "NoMoXcel no longer accepts this key. Remove it, then paste a new one.",
  unavailable: "The key is saved, but NoMoXcel isn't answering right now.",
};

export function NomoxcelConnection() {
  const [state, setState] = useState<State | null>(null);
  const [key, setKey] = useState("");
  const [error, setError] = useState<string | null>(null);
  const load = useCallback(async () => {
    setState(await nomoxcelConnection());
    setError(null);
  }, []);
  useEffect(() => {
    load().catch((e: Error) => setError(e.message));
  }, [load]);

  return (
    <div className="space-y-3 border-t border-outline pt-5">
      <h3 className="font-medium text-body">NoMoXcel</h3>
      <p className="text-sm text-muted">With NoMoXcel connected, a bitcoin wallet here can take its amount from a wallet there, so you don&apos;t type it twice. The key reads each wallet&apos;s name and total, never an address or a transaction.</p>
      {error ? <p className="text-sm text-error" role="alert">{error}</p> : null}
      {state?.key ? (
        <div className="flex flex-wrap items-center justify-between gap-3 text-sm">
          <p className="flex-1 min-w-[12rem]">{SAYS[state.status]}</p>
          <button type="button" className="btn-ghost text-xs py-1" aria-label="Remove NoMoXcel's key" onClick={() => void disconnectNomoxcel(state.key!).then(load).catch((e: Error) => setError(e.message))}>Remove</button>
        </div>
      ) : state?.installed ? (
        <ActionForm
          label="Connect"
          busyLabel="Connecting…"
          disabled={!key.trim()}
          run={async () => {
            const status = await connectNomoxcel(key);
            if (status === "refused") throw new Error("NoMoXcel didn't accept that key. Make a new one there and paste all of it.");
            setKey("");
            await load();
          }}
        >
          <Field id="nomoxcel-key" label="Key from NoMoXcel" hint="In NoMoXcel, open Settings, then FiatLife, and make a key.">
            <input id="nomoxcel-key" type="password" className="input font-mono" value={key} onChange={(e) => setKey(e.target.value)} autoComplete="off" spellCheck={false} />
          </Field>
        </ActionForm>
      ) : state ? (
        <p className="text-sm">This server doesn&apos;t know where NoMoXcel is. Install NoMoXcel on the same StartOS server, then restart FiatLife.</p>
      ) : null}
    </div>
  );
}
