import { useCallback, useEffect, useState } from "react";
import { listStatements, removeStatement, statementFile, type BillStatement } from "../../lib/billStatements";
import { parseDateInput } from "../../lib/dateInput";
import { saveFile } from "../../lib/files";
import { formatUsd } from "../../lib/format";
import { useOptionalNotices } from "../../lib/notices";
import { dayName } from "../networth/NetWorthChart";
import { DataTable, Panel } from "../ui";
import { period } from "./StatementsToReview";

/** What a bill came to each time, from its statements. Nothing for a bill that has none. */
export function BillAmounts({ billId, name }: { billId: string; name: string }) {
  const { notify } = useOptionalNotices();
  const [list, setList] = useState<BillStatement[]>([]);
  const load = useCallback(() => listStatements(billId).then(setList, (e: Error) => notify(e.message, "error")), [billId, notify]);
  useEffect(() => {
    setList([]);
    void load();
  }, [load]);

  const act = async (work: () => Promise<unknown>) => {
    try {
      await work();
    } catch (e) {
      notify((e as Error).message, "error");
    }
  };
  if (list.length === 0) return null;
  return (
    <Panel title="Amount each time" note="From its statements. The newest one sets the bill's amount and due date.">
      <DataTable label={`What ${name} came to each time`} columns={[{ label: "Due" }, { label: "Billing period", wide: true }, { label: "Amount", num: true }, { label: "", num: true }]}>
        {list.map((s) => {
          const due = dayName(parseDateInput(s.dueDate) ?? 0, true);
          return (
            <tr key={s.id}>
              <td>{due}{s.note ? <span className="block text-xs text-muted">{s.note}</span> : null}</td>
              <td className="text-muted max-sm:hidden">{period(s)}</td>
              <td className="num">{formatUsd(s.amount)}</td>
              <td className="text-right whitespace-nowrap">
                {s.file ? <button type="button" className="text-sm text-accent hover:underline mr-4" aria-label={`View the statement due ${due}`} onClick={() => void act(async () => saveFile(await statementFile(s), s.file!.name))}>View</button> : null}
                <button
                  type="button"
                  className="text-sm text-muted hover:text-error"
                  aria-label={`Remove the statement due ${due}`}
                  onClick={() => {
                    if (window.confirm(`Remove the statement due ${due}? The bill keeps its amount and due date until you change them or add another.`)) void act(() => removeStatement(s.id).then(load));
                  }}
                >
                  Remove
                </button>
              </td>
            </tr>
          );
        })}
      </DataTable>
    </Panel>
  );
}
