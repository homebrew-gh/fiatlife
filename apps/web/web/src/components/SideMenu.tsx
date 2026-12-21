import type { ReactNode } from "react";
import { Link, useLocation } from "react-router-dom";
import clsx from "clsx";
import { useSimpleFinData } from "../lib/simplefinData";
import { Logo } from "./Logo";
import { ThemeToggle } from "./ThemeToggle";

type Item = { to: string; label: string; icon: string; /** Pages opened from it, unless another item is closer. */ also?: string };

const ITEMS: Item[] = [
  { to: "/app", label: "Home", icon: "M3 10l7-6 7 6v7h-5v-4H8v4H3z" },
  { to: "/app/spending", label: "Spending", icon: "M4 4h12M4 10h12M4 16h7" },
  { to: "/app/bills", label: "Bills", icon: "M4 5h12v12H4zM4 9h12M8 3v4M12 3v4" },
  { to: "/app/accounts", label: "Accounts", icon: "M3 16l5-6 4 3 5-8", also: "/app/debt" },
  { to: "/app/debt/planner", label: "Debt plan", icon: "M3 4l5 6 3-2 6 8M17 11v5h-5" },
  { to: "/app/paycheck", label: "Paycheck", icon: "M3 5h14v10H3zM10 8v4" },
  { to: "/app/goals", label: "Goals", icon: "M5 17V3l10 3-10 4" },
];
const SETTINGS: Item = { to: "/app/settings", label: "Settings", icon: "M3 6h8M15 6h2M3 14h2M9 14h8M13 4v4M7 12v4" };

function current(path: string): string {
  if (path === "/app/net-worth") return "/app/accounts";
  const under = (base: string) => path === base || path.startsWith(`${base}/`);
  return ITEMS.flatMap((i) => [i.to, ...(i.also ? [i.also] : [])].filter((b) => b !== "/app" && under(b)).map((b) => ({ to: i.to, b })))
    .sort((a, b) => b.b.length - a.b.length)[0]?.to ?? (path === "/app" ? "/app" : path);
}

function Entry({ item, active }: { item: Item; active: boolean }) {
  return (
    <Link to={item.to} aria-current={active ? "page" : undefined} className={clsx("side-link", active && "side-link-active")}>
      <svg aria-hidden width="20" height="20" viewBox="0 0 20 20" fill="none" stroke="currentColor" strokeWidth="1.6" strokeLinecap="round" strokeLinejoin="round">
        <path d={item.icon} />
      </svg>
      {item.label}
    </Link>
  );
}

function when(ms: number): string {
  const d = new Date(ms);
  const time = d.toLocaleTimeString("en-US", { hour: "numeric", minute: "2-digit" });
  return d.toDateString() === new Date().toDateString() ? time : `${d.toLocaleDateString("en-US", { month: "short", day: "numeric" })}, ${time}`;
}

/** The menu down the left side of a wide window. */
export function SideMenu({ action, people }: { action: ReactNode; people?: ReactNode }) {
  const path = useLocation().pathname.replace(/\/$/, "");
  const { status } = useSimpleFinData();
  const open = current(path);
  return (
    <aside className="app-chrome hidden lg:flex w-60 shrink-0 flex-col gap-1 border-r px-3 py-5 overflow-y-auto">
      <Logo className="px-2 pb-4" />
      {people}
      <nav aria-label="Main" className="mt-2 flex flex-col gap-1">
        {ITEMS.map((i) => <Entry key={i.to} item={i} active={open === i.to} />)}
      </nav>
      <div className="flex-1" />
      {status?.connected && status.last_fetched_at_ms ? <p className="px-3 py-1 text-xs text-muted">Banks updated {when(status.last_fetched_at_ms)}</p> : null}
      <Entry item={SETTINGS} active={open === SETTINGS.to} />
      <div className="flex flex-wrap items-center gap-2 px-1 pt-2">
        <ThemeToggle />
        {action}
      </div>
    </aside>
  );
}
