/** Settings on FiatLife's own server. */
import { useCallback, useEffect, useState } from "react";
import { useNavigate } from "react-router-dom";
import { AccountsSection } from "../components/settings/AccountsSection";
import { SimpleFinSection } from "../components/settings/SimpleFinSection";
import { useAppSettingsData } from "../lib/appSettingsData";
import { useBankAccountsData } from "../lib/bankAccountsData";
import { FRESH, GETTING_STARTED } from "../lib/gettingStarted";
import * as session from "../lib/server/session";
import type { ImportReport, Invitation } from "../lib/server/session";
import { AgentKeysSection } from "./AgentKeysSection";
import { ConnectedAppsSection } from "./ConnectedAppsSection";
import { ActionForm, Field } from "./forms";
import { NostrKeysSection } from "./NostrKeysSection";
import { PasswordSection } from "./PasswordSection";
import { useHousehold, useSession } from "./SessionContext";

export function ServerSettings() {
  const { household } = useHousehold();
  const { accounts } = useBankAccountsData();
  const owner = household.role === "owner";
  // A new password ends the keys these two list.
  const [changed, setChanged] = useState(0);
  return (
    <div className="mx-auto w-full max-w-lg space-y-6">
      <div>
        <h1 className="page-title">Settings</h1>
        <p className="text-sm text-muted mt-1">Accounts, bank sync, your household and importing.</p>
      </div>
      <AccountsSection />
      <SimpleFinSection accounts={accounts} />
      <HouseholdSection />
      <SharingSection />
      <PasswordSection onChanged={() => setChanged((n) => n + 1)} />
      <NostrKeysSection />
      <AgentKeysSection key={`agents-${changed}`} />
      <ConnectedAppsSection key={`apps-${changed}`} />
      {owner ? <ImportSection /> : null}
      {household.role !== "reader" ? <ShowGettingStarted /> : null}
      <section className="card p-5 space-y-2">
        <h2 className="font-medium text-body">Data & Privacy</h2>
        <p className="text-sm text-muted">
          Your records and files are kept on this server. The SimpleFIN access token is encrypted there and never sent to your browser.
        </p>
      </section>
    </div>
  );
}

/** Brings the card on Home back, with nothing ticked but what is there. */
function ShowGettingStarted() {
  const { changeFlag, saving, loading } = useAppSettingsData();
  const navigate = useNavigate();
  return (
    <section className="card p-5 space-y-3">
      <div>
        <h2 className="font-medium text-body">Getting started</h2>
        <p className="text-sm text-muted mt-1">The first steps, with how to connect a phone and make a backup.</p>
      </div>
      <button type="button" className="btn-ghost text-sm" disabled={saving || loading} onClick={() => void changeFlag(GETTING_STARTED, () => JSON.stringify(FRESH)).then(() => navigate("/app"), () => {})}>
        Show on Home
      </button>
    </section>
  );
}

function HouseholdSection() {
  const { me, household, members } = useHousehold();
  const { state, choose } = useSession();
  const owner = household.role === "owner";
  const households = state.status === "signed-in" ? state.households : [];
  const [open, setOpen] = useState<Invitation[]>([]);
  const [who, setWho] = useState("");
  const [made, setMade] = useState<{ link: string | null } | null>(null);
  const [error, setError] = useState<string | null>(null);

  const load = useCallback(async () => {
    if (owner) setOpen(await session.invitations());
  }, [owner]);
  useEffect(() => {
    load().catch((e: Error) => setError(e.message));
  }, [load]);

  return (
    <section className="card p-5 space-y-4">
      <h2 className="font-medium text-body">{household.title}</h2>
      {households.length > 1 ? (
        <Field id="household" label="Household">
          <select id="household" className="input" value={household.slug} onChange={(e) => choose(e.target.value)}>
            {households.map((h) => (
              <option key={h.slug} value={h.slug}>
                {h.title}
              </option>
            ))}
          </select>
        </Field>
      ) : null}
      <ul className="divide-y divide-outline rounded-lg border border-outline text-sm">
        {members.map((m) => (
          <li key={m.user_id} className="flex justify-between gap-3 px-4 py-3">
            <span>
              {m.display_name}
              {m.user_id === me.id ? " (you)" : ""}
            </span>
            <span className="text-muted">{m.role}</span>
          </li>
        ))}
        {open.map((i) => (
          <li key={i.id} className="flex items-center justify-between gap-3 px-4 py-3">
            <span className="min-w-0 truncate text-muted">Invited: {i.email ?? i.nostr_pubkey}</span>
            <button
              type="button"
              className="btn-ghost text-xs py-1 shrink-0"
              onClick={() => session.revokeInvitation(i.id).then(load).catch((e: Error) => setError(e.message))}
            >
              Take back
            </button>
          </li>
        ))}
      </ul>
      {error ? (
        <p className="text-sm text-error" role="alert">
          {error}
        </p>
      ) : null}
      {owner ? (
        <ActionForm
          label="Invite"
          busyLabel="Inviting…"
          disabled={!who.trim()}
          run={async () => {
            const w = who.trim();
            setMade(await session.invite(w.startsWith("npub1") ? { npub: w } : { email: w }));
            setWho("");
            await load();
          }}
        >
          <Field id="invite" label="Invite someone" hint="They will see every bill and the budget, and whatever else each of you shares.">
            <input id="invite" className="input" value={who} onChange={(e) => setWho(e.target.value)} placeholder="Email address or npub1…" autoCapitalize="none" autoComplete="off" />
          </Field>
          {made ? (
            made.link ? (
              <div className="notice-panel p-3 text-sm space-y-1">
                <p>Send them this link. It works once, for 7 days, and lets whoever has it join.</p>
                <p className="font-mono text-xs break-all">{made.link}</p>
              </div>
            ) : (
              <p className="notice-panel p-3 text-sm">They can join now by signing in here with that key.</p>
            )
          ) : null}
        </ActionForm>
      ) : null}
    </section>
  );
}

const SHARED: { label: string; types: string[] }[] = [
  { label: "Bank accounts", types: ["bank_account"] },
  { label: "Cards and loans", types: ["credit_account"] },
  { label: "Bitcoin and cash", types: ["btc_wallet", "cash_holding"] },
  { label: "Goals", types: ["goal"] },
  { label: "Paycheck", types: ["paycheck_settings"] },
];

function SharingSection() {
  const { members } = useHousehold();
  const [said, setSaid] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  if (members.length < 2) return null;

  const share = async (label: string, types: string[], visibility: "household" | "private") => {
    setBusy(true);
    try {
      const { changed } = await session.shareAll(types, visibility);
      const what = `${changed} record${changed === 1 ? "" : "s"}`;
      setSaid(`${label}: ${visibility === "household" ? `${what} shared` : `${what} made private`}.`);
    } catch (e) {
      const message = e instanceof Error ? e.message : String(e);
      // The server changes all of them or none, and a joint account can't be private.
      setSaid(`${label}: ${/\bjoint\b/.test(message) ? "nothing changed. A joint account can't be private; untick it under Joint accounts first." : message}`);
    } finally {
      setBusy(false);
    }
  };

  return (
    <section className="card p-5 space-y-3">
      <div>
        <h2 className="font-medium text-body">Sharing</h2>
        <p className="text-sm text-muted mt-1">
          Share all of your own records of a kind, or make them private. The combined view only counts what is shared. Bills and the budget are always shared.
        </p>
      </div>
      <ul className="divide-y divide-outline rounded-lg border border-outline text-sm">
        {SHARED.map(({ label, types }) => (
          <li key={label} className="flex items-center justify-between gap-3 px-4 py-2">
            <span>{label}</span>
            <span className="flex gap-1 shrink-0">
              <button type="button" className="btn-ghost text-xs py-1" disabled={busy} onClick={() => void share(label, types, "household")}>
                Share all
              </button>
              <button type="button" className="btn-ghost text-xs py-1" disabled={busy} onClick={() => void share(label, types, "private")}>
                Make private
              </button>
            </span>
          </li>
        ))}
      </ul>
      <JointAccounts say={setSaid} />
      {said ? (
        <p className="text-sm" role="status">
          {said}
        </p>
      ) : null}
    </section>
  );
}

const JOINT_TYPES = ["bank_account", "credit_account", "btc_wallet", "cash_holding", "goal"];

/** Which of my shared accounts are both people's. */
function JointAccounts({ say }: { say: (text: string) => void }) {
  const { me } = useHousehold();
  const { records } = session.household();
  const [, redraw] = useState(0);
  const mine = JOINT_TYPES.flatMap((type) => records.own(type, me.id).map((r) => ({ ...r, type }))).filter((r) => r.shared);
  if (!mine.length) return null;
  const mark = async (r: (typeof mine)[number], joint: boolean) => {
    try {
      await records.setJoint(r.type, r.id, joint);
      say(`${r.name} is now ${joint ? "joint" : "yours alone"}.`);
    } catch (e) {
      say(`${r.name}: ${e instanceof Error ? e.message : String(e)}`);
    }
    redraw((n) => n + 1);
  };
  return (
    <details>
      <summary className="cursor-pointer text-sm font-medium">Joint accounts</summary>
      <p className="text-sm text-muted mt-1">A joint account counts in the combined view, and in neither person&apos;s own.</p>
      <ul className="mt-2 space-y-1">
        {mine.map((r) => (
          <li key={r.id}>
            <label className="flex items-center gap-2 text-sm cursor-pointer">
              <input type="checkbox" checked={r.joint} onChange={(e) => void mark(r, e.target.checked)} />
              {r.name}
            </label>
          </li>
        ))}
      </ul>
    </details>
  );
}

const words = (s: string) => s.replace(/_/g, " ");

function ImportSection() {
  const [zip, setZip] = useState<File | null>(null);
  const [report, setReport] = useState<ImportReport | null>(null);
  const ready = report?.dry_run === true && report.status === "ok";

  return (
    <section className="card p-5 space-y-3">
      <div>
        <h2 className="font-medium text-body">Import</h2>
        <p className="text-sm text-muted mt-1">
          Bring in an &quot;Export everything&quot; zip from the old app. Check it first: that changes nothing and shows what would happen. Importing the same zip twice adds nothing.
        </p>
      </div>
      <Field id="import-zip" label="Export zip">
        <input
          id="import-zip"
          type="file"
          accept=".zip,application/zip"
          className="block w-full text-sm"
          onChange={(e) => {
            setZip(e.target.files?.[0] ?? null);
            setReport(null);
          }}
        />
      </Field>
      <ActionForm
        key={ready ? "import" : "check"}
        label={ready ? "Import now" : "Check the zip"}
        busyLabel={ready ? "Importing…" : "Checking…"}
        disabled={!zip}
        run={async () => {
          if (zip) setReport(await session.importZip(zip, !ready));
        }}
      >
        {report ? <Report report={report} /> : null}
      </ActionForm>
    </section>
  );
}

function Report({ report }: { report: ImportReport }) {
  const looks = Object.entries(report.needs_look).filter(([, list]) => list.length > 0);
  const failed = report.status !== "ok";
  return (
    <div className="notice-panel p-3 text-sm space-y-3">
      <p className={failed ? "text-error" : "font-medium"}>
        {failed ? "Nothing was imported. See the problems below." : report.dry_run ? "This is what an import would do. Nothing has changed yet." : "Imported. Reload the page to see your records."}
      </p>
      <table className="w-full text-left">
        <thead className="text-muted">
          <tr>
            <th className="font-normal">In the app afterwards</th>
            <th className="font-normal text-right">Records</th>
            <th className="font-normal text-right">{report.dry_run ? "To add" : "Added"}</th>
          </tr>
        </thead>
        <tbody>
          {Object.entries(report.expected_in_app).map(([type, n]) => (
            <tr key={type} className="border-t border-outline/50">
              <td className="py-1">{words(type)}</td>
              <td className="py-1 text-right money">{n}</td>
              <td className="py-1 text-right money">{report.rows[type] ?? 0}</td>
            </tr>
          ))}
        </tbody>
      </table>
      <p>
        Files: {report.files.stored} of {report.files.referenced} stored. SimpleFIN: {words(report.simplefin)}.
      </p>
      {looks.length ? (
        <details open={failed}>
          <summary className="cursor-pointer font-medium">Needs a look ({looks.reduce((n, [, l]) => n + l.length, 0)})</summary>
          {looks.map(([kind, list]) => (
            <div key={kind} className="mt-2">
              <p>{words(kind)}</p>
              <ul className="font-mono text-xs break-all text-muted">
                {list.map((x, i) => (
                  <li key={i}>
                    {x.d_tag} {x.field}
                  </li>
                ))}
              </ul>
            </div>
          ))}
        </details>
      ) : null}
      {!report.dry_run && !failed ? (
        <button type="button" className="btn-ghost text-sm" onClick={() => location.reload()}>
          Reload
        </button>
      ) : null}
    </div>
  );
}
