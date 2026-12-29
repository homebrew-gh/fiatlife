/** Keys that let an AI agent use this household over MCP: make one, see when it was used, remove it. */
import { useCallback, useEffect, useState } from "react";
import { send } from "../lib/server/http";
import { ActionForm, Field } from "./forms";
import { useHousehold } from "./SessionContext";

type AgentKey = { id: string; kind: string; label: string; created_utc: string; last_used_utc: string | null };

const day = (utc: string) => new Date(utc).toLocaleDateString("en-US", { month: "short", day: "numeric", year: "numeric" });

export function AgentKeysSection() {
  const { household } = useHousehold();
  const [keys, setKeys] = useState<AgentKey[]>([]);
  const [name, setName] = useState("");
  const [shared, setShared] = useState(false);
  const [made, setMade] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);

  const load = useCallback(async () => {
    const a = await send<{ tokens: AgentKey[] }>("/auth/tokens");
    setKeys(a.tokens.filter((k) => k.kind === "mcp"));
  }, []);
  useEffect(() => {
    load().catch((e: Error) => setError(e.message));
  }, [load]);

  return (
    <section className="card p-5 space-y-4">
      <div>
        <h2 className="font-medium text-body">Agent keys</h2>
        <p className="text-sm text-muted mt-1">
          A key lets an AI agent read this household, sort its transactions into categories, and fill in a paycheck from your paystub or a bill from its statement for you to review. It can&apos;t add those itself, pay a bill, delete a record or change a category that a person chose, and you can undo its sorting in Spending.
        </p>
      </div>
      {keys.length ? (
        <ul className="divide-y divide-outline rounded-lg border border-outline text-sm">
          {keys.map((k) => (
            <li key={k.id} className="flex items-center justify-between gap-3 px-4 py-3">
              <span className="min-w-0">
                <span className="block truncate">{k.label}</span>
                <span className="block text-xs text-muted">{k.last_used_utc ? `Last used ${day(k.last_used_utc)}` : `Made ${day(k.created_utc)}, not used yet`}</span>
              </span>
              <button
                type="button"
                className="btn-ghost text-xs py-1 shrink-0"
                aria-label={`Remove ${k.label}`}
                onClick={() => send(`/auth/tokens/${k.id}`, { method: "DELETE" }).then(load).catch((e: Error) => setError(e.message))}
              >
                Remove
              </button>
            </li>
          ))}
        </ul>
      ) : null}
      {error ? <p className="text-sm text-error" role="alert">{error}</p> : null}
      <ActionForm
        label="Make a key"
        busyLabel="Making…"
        disabled={!name.trim()}
        run={async () => {
          const { token } = await send<{ token: string }>("/auth/tokens", {
            json: { kind: "mcp", label: name.trim(), scopes: ["read", "draft"], households: [household.slug], allowed_visibilities: shared ? ["household"] : ["household", "private"] },
          });
          setMade(token);
          setName("");
          await load();
        }}
      >
        <Field id="agent-name" label="Name" hint="Shown beside what the agent sorts.">
          <input id="agent-name" className="input" value={name} onChange={(e) => setName(e.target.value)} placeholder="Budget agent" autoComplete="off" />
        </Field>
        <label className="flex items-center gap-2 text-sm">
          <input type="checkbox" checked={shared} onChange={(e) => setShared(e.target.checked)} />
          Only what the household shares, not my private accounts
        </label>
        {made ? (
          <div className="notice-panel p-3 text-sm space-y-2">
            <p>Copy the key now. It won&apos;t be shown again, and whoever has it can read your finances here.</p>
            <p className="font-mono text-xs break-all select-all">{made}</p>
            <p>The agent connects to this address, with the key as its bearer token:</p>
            <p className="font-mono text-xs break-all select-all">{`${window.location.origin}/mcp`}</p>
          </div>
        ) : null}
      </ActionForm>
    </section>
  );
}
