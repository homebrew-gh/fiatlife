/** Changing the password. The first one is random, made by StartOS. */
import { useState } from "react";
import { SecretInput } from "../components/SecretInput";
import { changePassword, MIN_PASSWORD } from "../lib/server/session";
import { ActionForm, Field } from "./forms";
import { useHousehold } from "./SessionContext";

export function PasswordSection({ onChanged }: { onChanged: () => void }) {
  const { me } = useHousehold();
  const [open, setOpen] = useState(false);
  const [done, setDone] = useState(false);
  const [current, setCurrent] = useState("");
  const [next, setNext] = useState("");
  const show = (o: boolean) => {
    setOpen(o);
    setDone(false);
    setCurrent("");
    setNext("");
  };

  return (
    <section className="card p-5 space-y-4">
      <div>
        <h2 className="font-medium text-body">Password</h2>
        <p className="text-sm text-muted mt-1">You sign in as {me.username}.</p>
      </div>
      {!me.has_password ? (
        <p className="text-sm">You have no password yet. To set one, stop FiatLife on your server, run Reset an Account, start it again and open the link it gives you.</p>
      ) : open ? (
        <>
          <ActionForm
            label="Change password"
            busyLabel="Changing…"
            disabled={!current || next.length < MIN_PASSWORD}
            run={async () => {
              await changePassword(current, next);
              show(false);
              setDone(true);
              onChanged();
            }}
          >
            <p className="notice-panel p-3 text-sm">This signs out your other devices and stops your agent keys and the key CypherLog uses. You will need to make those again.</p>
            {/* So that a password manager knows whose password this is. */}
            <input className="sr-only" tabIndex={-1} aria-hidden type="text" autoComplete="username" value={me.username} readOnly />
            <Field id="current-password" label="Current password">
              <SecretInput id="current-password" value={current} onChange={(e) => setCurrent(e.target.value)} autoComplete="current-password" />
            </Field>
            <Field id="changed-password" label="New password" hint={`At least ${MIN_PASSWORD} characters. Save it in your password manager.`}>
              <SecretInput id="changed-password" value={next} onChange={(e) => setNext(e.target.value)} autoComplete="new-password" />
            </Field>
          </ActionForm>
          <button type="button" className="btn-ghost w-full" onClick={() => show(false)}>Cancel</button>
        </>
      ) : (
        <>
          {done ? <p className="text-sm" role="status">Password changed. Your other devices have to sign in again.</p> : null}
          <button type="button" className="btn-ghost text-sm" onClick={() => show(true)}>Change password</button>
        </>
      )}
    </section>
  );
}
