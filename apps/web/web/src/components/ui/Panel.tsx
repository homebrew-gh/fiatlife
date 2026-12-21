import clsx from "clsx";
import type { ReactNode } from "react";

/** A titled card on a wide page. `className` places it on the page's grid. */
export function Panel({ title, note, right, className, children }: { title: string; note?: ReactNode; right?: ReactNode; className?: string; children: ReactNode }) {
  return (
    <section className={clsx("card p-5 min-w-0 flex flex-col gap-3", className)}>
      <div className="flex flex-wrap items-baseline justify-between gap-x-4 gap-y-2">
        <div className="min-w-0">
          <h2 className="font-semibold">{title}</h2>
          {note ? <p className="text-sm text-muted mt-0.5">{note}</p> : null}
        </div>
        {right}
      </div>
      {children}
    </section>
  );
}
