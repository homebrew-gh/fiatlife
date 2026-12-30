import { useCallback, useEffect, useState } from "react";
import { formatUsd } from "../../lib/format";
import { useOptionalNotices } from "../../lib/notices";
import { discardPaycheckDraft, draftPaystub, listPaycheckDrafts, logPaycheckDraft, sameDay, type PaycheckDraft } from "../../lib/paycheckDrafts";
import { isBonusCheck, type PaycheckLogEntry } from "../../lib/salary";
import { useSalaryData } from "../../lib/salaryData";
import { dayName } from "../networth/NetWorthChart";
import { DataTable, ErrorBanner, Panel } from "../ui";
import { LogPaycheckSheet } from "./LogPaycheckSheet";

/** Paychecks an agent filled in. Nothing counts until the person has looked it over and logged it. */
export function PaychecksToReview() {
  const { config, calculation, loading, reload, removePaycheckLog } = useSalaryData();
  const { notify } = useOptionalNotices();
  const [drafts, setDrafts] = useState<PaycheckDraft[]>([]);
  const [open, setOpen] = useState<PaycheckDraft | null>(null);
  const [error, setError] = useState<string | null>(null);

  const refresh = useCallback(async () => {
    try {
      setDrafts(await listPaycheckDrafts());
      setError(null);
    } catch (e) {
      setError((e as Error).message);
    }
  }, []);
  // Also on coming back to the page, since the agent works somewhere else.
  useEffect(() => {
    void refresh();
    const again = () => void refresh();
    window.addEventListener("focus", again);
    return () => window.removeEventListener("focus", again);
  }, [refresh]);

  const log = async (draft: PaycheckDraft, entry: PaycheckLogEntry) => {
    await logPaycheckDraft(draft, entry);
    // It is logged now; an estimate that can't be removed says so itself and can be deleted by hand.
    for (const e of sameDay(config.paycheckLog ?? [], entry).estimates) await removePaycheckLog(e.id).catch(() => {});
    notify(`Logged the ${dayName(entry.payDate, true)} paycheck`, "success");
    await Promise.all([reload(), refresh()]);
  };
  const discard = async (d: PaycheckDraft) => {
    if (!window.confirm(`Discard the ${dayName(d.entry.payDate, true)} paycheck? It won't be logged.`)) return;
    try {
      await discardPaycheckDraft(d.id);
    } catch (e) {
      notify((e as Error).message, "error");
    }
    await refresh();
  };

  if (error) return <ErrorBanner message={error} />;
  if (drafts.length === 0 || loading) return null;
  return (
    <>
      <Panel title="Paychecks to review" note="Filled in from a paystub. They count once you log them.">
        <DataTable label="Paychecks to review" columns={[{ label: "Payday" }, { label: "Gross", num: true, wide: true }, { label: "Taxes", num: true, wide: true }, { label: "Take-home", num: true }, { label: "", num: true }]}>
          {drafts.map((d) => {
            const day = dayName(d.entry.payDate, true);
            return (
              <tr key={d.id}>
                <td>
                  <span className="font-medium">{day}</span>
                  <span className="block text-xs text-muted">{[isBonusCheck(d.entry) ? "Bonus check" : "", d.from ? `From ${d.from}` : "", d.entry.attachmentHash ? "paystub attached" : ""].filter(Boolean).join(", ")}</span>
                </td>
                <td className="num max-sm:hidden">{formatUsd(d.entry.grossPay)}</td>
                <td className="num max-sm:hidden">{formatUsd(d.entry.totalTaxes ?? 0)}</td>
                <td className="num font-semibold">{formatUsd(d.entry.netPay)}</td>
                <td className="text-right whitespace-nowrap">
                  <button type="button" className="text-sm text-muted hover:text-error mr-4" aria-label={`Discard the ${day} paycheck`} onClick={() => void discard(d)}>Discard</button>
                  <button type="button" className="btn-primary text-sm py-1" aria-label={`Review the ${day} paycheck`} onClick={() => setOpen(d)}>Review</button>
                </td>
              </tr>
            );
          })}
        </DataTable>
      </Panel>
      {open ? (
        <LogPaycheckSheet
          key={open.id}
          open
          onClose={() => setOpen(null)}
          config={config}
          calculation={calculation}
          editing={open.entry}
          review={{ message: open.message, paystub: () => draftPaystub(open.id) }}
          onSave={(entry) => log(open, entry)}
        />
      ) : null}
    </>
  );
}
