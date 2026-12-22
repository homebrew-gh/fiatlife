/** The app on FiatLife's own server: sign-in, then the same screens as before. */
import { useCallback, useEffect, useMemo, useState, type ReactNode } from "react";
import clsx from "clsx";
import { Navigate, Route, Routes, useLocation } from "react-router-dom";
import { appRoutes } from "../App";
import { AuthCard } from "../components/AuthCard";
import { SegmentedControl } from "../components/ui";
import { household } from "../lib/server/session";
import { parseSalaryRecord } from "../lib/salary";
import { useView, ViewContext, type View } from "../lib/view";
import { AppFrame } from "../routes/AppShell";
import { ServerSettings } from "./ServerSettings";
import { SessionProvider, useHousehold, useSession } from "./SessionContext";
import { FirstHousehold, Join, ResetPassword, SignIn } from "./SignIn";

export default function ServerApp() {
  return (
    <SessionProvider>
      <Gate />
    </SessionProvider>
  );
}

function Gate() {
  const { state, refresh, signOut } = useSession();
  const { pathname } = useLocation();

  // Browsers drop the sign-in cookie here, so signing in would only lead back to signing in.
  if (!window.isSecureContext) return <NeedsHttps />;
  // These links work whether or not someone is signed in on this browser.
  if (pathname === "/reset-password") return <ResetPassword />;
  if (state.status === "loading") return <p className="p-8 text-center text-muted">Loading…</p>;
  if (state.status === "unreachable") {
    return (
      <AuthCard title="Can't reach the server" subtitle={state.message}>
        <button type="button" className="btn-primary w-full" onClick={() => void refresh()}>
          Try again
        </button>
      </AuthCard>
    );
  }
  if (state.status !== "signed-in") return pathname === "/invite" ? <Join /> : <SignIn />;
  if (!state.household) return <FirstHousehold />;
  return (
    <Views key={state.household.slug}>
      <Routes>
        {appRoutes(
          <AppFrame
            banner={<ViewSwitch className="mb-5" />}
            people={<ViewSwitch always />}
            action={
              <button type="button" className="btn-ghost text-sm py-1.5" onClick={() => void signOut()}>
                Sign out
              </button>
            }
          />,
          <ServerSettings />,
        )}
        <Route path="*" element={<Navigate to="/app" replace />} />
      </Routes>
    </Views>
  );
}

function NeedsHttps() {
  return (
    <AuthCard title="Open FiatLife over https" subtitle="This address isn't encrypted, so FiatLife won't sign you in here.">
      <div className="space-y-3 text-sm">
        <p>In StartOS, open FiatLife&apos;s Web UI and use one of the addresses that start with https://.</p>
        <p>
          If your browser warns about the certificate, this device doesn&apos;t trust your server yet. Start9 explains how to{" "}
          <a className="text-accent underline" href="https://docs.start9.com/start-os/trust-ca.html" target="_blank" rel="noreferrer">
            trust its certificate
          </a>
          .
        </p>
      </div>
    </AuthCard>
  );
}

/** The screens the switch applies to; the others always show everything. */
const SWITCHED = ["/app", "/app/spending", "/app/bills", "/app/accounts", "/app/debt/planner", "/app/paycheck", "/app/goals"];

function Views({ children }: { children: ReactNode }) {
  const { me, members } = useHousehold();
  const [person, setPerson] = useState<string | null>(null);
  const [othersPay, setOthersPay] = useState<View["othersPay"]>([]);
  const path = useLocation().pathname.replace(/\/$/, "");

  useEffect(() => {
    let live = true;
    const others = members.filter((m) => m.user_id !== me.id);
    void Promise.all(
      others.map(async (m) => {
        const pay = await household().records.payOf(m.user_id).catch(() => null);
        return { userId: m.user_id, name: m.display_name, pay: pay && parseSalaryRecord(JSON.stringify(pay)) };
      }),
    ).then((list) => live && setOthersPay(list));
    return () => {
      live = false;
    };
  }, [me.id, members]);

  const owner = useCallback((type: string, id: string) => household().records.person(type, id), []);
  const shown = SWITCHED.includes(path) ? person : null;
  const value = useMemo<View>(() => ({ person: shown, mine: shown === me.id, people: members.map((m) => ({ id: m.user_id, name: m.display_name })), show: setPerson, owner, othersPay }), [shown, me.id, members, owner, othersPay]);
  return <ViewContext.Provider value={value}>{children}</ViewContext.Provider>;
}

/**
 * Everyone's figures together, or one person's. Only where there is more than one person. `always`
 * keeps its place on screens it doesn't apply to, switched off.
 */
function ViewSwitch({ always, className }: { always?: boolean; className?: string }) {
  const { me, members } = useHousehold();
  const { person, show } = useView();
  const path = useLocation().pathname.replace(/\/$/, "");
  const applies = SWITCHED.includes(path);
  if (members.length < 2 || !(applies || always)) return null;
  const others = members.filter((m) => m.user_id !== me.id);
  return (
    <fieldset disabled={!applies} className={clsx(className, !applies && "opacity-50")} title={applies ? undefined : "This page shows everyone together"}>
    <SegmentedControl
      ariaLabel="Whose finances to show"
      options={[{ id: "", label: "Combined" }, { id: me.id, label: "Mine" }, ...others.map((m) => ({ id: m.user_id, label: m.display_name }))]}
      value={person ?? ""}
      onChange={(id) => show(id || null)}
    />
    </fieldset>
  );
}
