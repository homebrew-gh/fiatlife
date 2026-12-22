import { useState, type ReactNode } from "react";
import { Link, Navigate, NavLink, Outlet, useLocation, useNavigate } from "react-router-dom";
import clsx from "clsx";
import { Logo } from "../components/Logo";
import { ThemeToggle } from "../components/ThemeToggle";
import { AppSettingsDataProvider } from "../lib/appSettingsData";
import { BankAccountsDataProvider } from "../lib/bankAccountsData";
import { BitcoinDataProvider } from "../lib/bitcoinData";
import { BillersDataProvider } from "../lib/billersData";
import { BillsDataProvider } from "../lib/billsData";
import { BudgetDataProvider } from "../lib/budgetData";
import { DebtDataProvider } from "../lib/debtData";
import { GoalsDataProvider } from "../lib/goalsData";
import { PhysicalCashDataProvider } from "../lib/physicalCashData";
import { SalaryDataProvider } from "../lib/salaryData";
import { SimpleFinDataProvider } from "../lib/simplefinData";
import { SpendingDataProvider } from "../lib/spendingData";
import { SyncStatusProvider } from "../lib/syncStatus";
import { SideMenu } from "../components/SideMenu";
import { SyncStatusOverlay } from "../components/SyncStatusOverlay";
import { useAuth } from "../lib/auth";
import { hasRelayConfigured } from "../lib/relayUrl";

/** `also`: pages opened from the tab that keep it highlighted. */
const TABS: { to: string; label: string; also?: string[] }[] = [
  { to: "/app", label: "Home", also: ["/app/paycheck", "/app/goals"] },
  { to: "/app/spending", label: "Spending" },
  { to: "/app/bills", label: "Bills" },
  { to: "/app/accounts", label: "Accounts", also: ["/app/debt"] },
];

function isUnder(path: string, base: string): boolean {
  return path === base || path.startsWith(`${base}/`);
}

function tabIsActive(tab: (typeof TABS)[number], path: string): boolean {
  if (tab.to === "/app") {
    return path === "/app" || path === "/app/" || (tab.also ?? []).some((p) => isUnder(path, p));
  }
  return [tab.to, ...(tab.also ?? [])].some((p) => isUnder(path, p));
}

export function AppShell() {
  const { status, loading, lock } = useAuth();
  const navigate = useNavigate();
  const [locking, setLocking] = useState(false);

  if (loading) return null;
  if (!status?.has_state) return <Navigate to="/setup" replace />;
  if (!status.unlocked) return <Navigate to="/unlock" replace />;
  if (!hasRelayConfigured(status)) return <Navigate to="/relay-setup" replace />;

  const onLock = async () => {
    if (locking) return;
    setLocking(true);
    try {
      await lock();
      navigate("/unlock", { replace: true });
    } finally {
      setLocking(false);
    }
  };

  return (
    <AppFrame
      action={
        <button
          type="button"
          className="btn-ghost text-sm py-1.5"
          onClick={() => void onLock()}
          disabled={locking}
        >
          {locking ? "Locking…" : "Lock"}
        </button>
      }
    />
  );
}

/** Screens laid out for the whole window; the rest read better in a column. */
const WIDE = ["/app", "/app/spending", "/app/bills", "/app/accounts", "/app/debt/planner", "/app/goals", "/app/paycheck"];

/** The records' providers around the open screen, with a side menu, or tabs where there's no room. */
export function AppFrame({ action, banner, people }: { action: ReactNode; banner?: ReactNode; /** The side menu's own copy of `banner`. */ people?: ReactNode }) {
  const path = useLocation().pathname.replace(/\/$/, "");
  const width = WIDE.includes(path) ? "max-w-5xl lg:max-w-[1440px]" : "max-w-5xl";
  return (
    <SyncStatusProvider>
    <BillsDataProvider>
    <BillersDataProvider>
    <AppSettingsDataProvider>
    <BankAccountsDataProvider>
    <BitcoinDataProvider>
    <PhysicalCashDataProvider>
    <SalaryDataProvider>
    <GoalsDataProvider>
    <DebtDataProvider>
    <SimpleFinDataProvider>
    <SpendingDataProvider>
    <BudgetDataProvider>
    <div className="h-full flex">
      <SideMenu action={action} people={people} />
      <div className="flex-1 min-w-0 flex flex-col">
        <header className="app-chrome border-b sticky top-0 z-10 lg:hidden">
          <div className="mx-auto max-w-5xl px-4 h-14 flex items-center justify-between gap-3">
            <Logo className="text-base" />
            <div className="flex items-center gap-2">
              <ThemeToggle />
              <NavLink
                to="/app/settings"
                className={({ isActive }) => clsx("btn-ghost text-sm py-1.5", isActive && "text-accent")}
                aria-label="Settings"
              >
                Settings
              </NavLink>
              {/* Spacer + divider keeps Lock away from Settings to avoid mis-taps. */}
              <span className="h-5 w-px bg-outline/60 mx-1" aria-hidden="true" />
              {action}
            </div>
          </div>
        </header>

        <main className="flex-1 overflow-y-auto">
          <div className={clsx("mx-auto px-4 py-6 lg:px-8", width)}>
            {banner ? <div className="lg:hidden">{banner}</div> : null}
            <Outlet />
          </div>
        </main>

        <nav className="app-chrome border-t sticky bottom-0 z-10 lg:hidden" aria-label="Main">
          <div className="mx-auto max-w-5xl px-2 py-2 flex justify-between gap-1 overflow-x-auto">
            {TABS.map((tab) => {
              const active = tabIsActive(tab, path);
              return (
                <Link
                  key={tab.to}
                  to={tab.to}
                  aria-current={active ? "page" : undefined}
                  className={clsx("nav-tab min-w-[4.5rem]", active && "nav-tab-active")}
                >
                  <span>{tab.label}</span>
                </Link>
              );
            })}
          </div>
        </nav>
      </div>
      <SyncStatusOverlay />
    </div>
    </BudgetDataProvider>
    </SpendingDataProvider>
    </SimpleFinDataProvider>
    </DebtDataProvider>
    </GoalsDataProvider>
    </SalaryDataProvider>
    </PhysicalCashDataProvider>
    </BitcoinDataProvider>
    </BankAccountsDataProvider>
    </AppSettingsDataProvider>
    </BillersDataProvider>
    </BillsDataProvider>
    </SyncStatusProvider>
  );
}
