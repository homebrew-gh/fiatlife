/** What to do next on a new server. It goes away when everything is ticked, or when the person closes it. */
import { useState, type ReactNode } from "react";
import { AddFirstBill } from "../components/bills/AddFirstBill";
import type { GettingStarted } from "../lib/gettingStarted";
import { useHousehold } from "./SessionContext";

const GUIDE = "https://scrappletown.com/start9/";

export function GettingStartedCard({ state, hasBill, save }: { state: GettingStarted; hasBill: boolean; save: (edit: Partial<GettingStarted>) => Promise<unknown> }) {
  const { household } = useHousehold();
  return (
    <section className="card space-y-4 p-5" aria-labelledby="getting-started">
      <div className="flex items-start justify-between gap-3">
        <h2 id="getting-started" className="section-title">Getting started</h2>
        <button type="button" className="btn-ghost shrink-0 text-xs py-1" onClick={() => void save({ closed: true })}>Close</button>
      </div>
      <ul className="divide-y divide-outline rounded-lg border border-outline text-sm">
        <Item title="Add your first bill" done={hasBill} action={<AddFirstBill />} />
        <Item title="Connect your phone" done={state.phone} onDone={(phone) => void save({ phone })} steps={<PhoneSteps />} />
        <Item title="Make a backup" done={state.backup} onDone={(backup) => void save({ backup })} steps={<p>In StartOS, open System, then Backups, and choose Create.</p>} />
      </ul>
      {household.role === "owner" ? <p className="text-sm text-muted">You can also invite someone in Settings.</p> : null}
    </section>
  );
}

function PhoneSteps() {
  return (
    <div className="space-y-2">
      <ol className="list-decimal space-y-1 pl-5">
        <li>Install the FiatLife app.</li>
        <li>In StartOS, open FiatLife and choose Interfaces.</li>
        <li>Find the https:// address marked Private under your StartTunnel gateway. If you don&apos;t use StartTunnel, find the .local one.</li>
        <li>Click QR next to it and scan the code in the app.</li>
      </ol>
      <p>
        New to this?{" "}
        <a className="text-accent underline" href={GUIDE} target="_blank" rel="noreferrer">Get your phone ready first</a>.
      </p>
    </div>
  );
}

/** One line of the list. `onDone` makes it one that the person ticks. */
function Item({ title, done, onDone, action, steps }: { title: string; done: boolean; onDone?: (done: boolean) => void; action?: ReactNode; steps?: ReactNode }) {
  const [open, setOpen] = useState(false);
  return (
    <li className="px-4 py-3">
      <div className="flex flex-wrap items-center justify-between gap-3">
        <label className="flex min-w-0 items-center gap-3">
          <input type="checkbox" className="h-4 w-4" checked={done} disabled={!onDone} onChange={(e) => onDone?.(e.target.checked)} />
          <span className={done ? "text-muted line-through" : "font-medium"}>{title}</span>
        </label>
        {done ? null : (action ?? (
          <button type="button" className="btn-ghost shrink-0 text-sm" aria-expanded={open} onClick={() => setOpen(!open)}>{open ? "Hide" : "Show me how"}</button>
        ))}
      </div>
      {open && !done ? <div className="mt-3 text-muted">{steps}</div> : null}
    </li>
  );
}
