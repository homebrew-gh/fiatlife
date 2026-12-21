import type { Bill } from "../../lib/bill";
import { formatUsd } from "../../lib/format";
import { usePeople } from "../../lib/view";

export type HouseholdBill = Required<Pick<Bill, "personUserId" | "coverage" | "coveredAmount" | "coveredBy">>;

export function householdOf(bill: Bill | undefined): HouseholdBill {
  return {
    personUserId: bill?.personUserId ?? null,
    coverage: bill?.coverage ?? "none",
    coveredAmount: bill?.coveredAmount ?? null,
    coveredBy: bill?.coveredBy ?? "",
  };
}

/** Whose bill it is, and whether someone else pays it: covered money stays out of the totals. */
export function BillHousehold({ value, onChange }: { value: HouseholdBill; onChange: (v: HouseholdBill) => void }) {
  const people = usePeople();
  const covered = value.coverage !== "none";
  return (
    <div className="space-y-3">
      {people.length > 1 ? (
        <div>
          <label className="label" htmlFor="bill-person">
            Whose bill
          </label>
          <select id="bill-person" className="input" value={value.personUserId ?? ""} onChange={(e) => onChange({ ...value, personUserId: e.target.value || null })}>
            <option value="">Not tagged</option>
            {people.map((p) => (
              <option key={p.id} value={p.id}>
                {p.name}
              </option>
            ))}
          </select>
          <p className="text-xs text-muted mt-1">An untagged bill counts under whoever added it.</p>
        </div>
      ) : null}
      <div className="grid grid-cols-2 gap-3">
        <div>
          <label className="label" htmlFor="bill-coverage">
            Paid by someone else
          </label>
          <select
            id="bill-coverage"
            className="input"
            value={value.coverage}
            onChange={(e) => {
              const coverage = e.target.value as HouseholdBill["coverage"];
              onChange({ ...value, coverage, coveredAmount: coverage === "partial" ? value.coveredAmount : null, coveredBy: coverage === "none" ? "" : value.coveredBy });
            }}
          >
            <option value="none">No</option>
            <option value="full">All of it</option>
            <option value="partial">Part of it</option>
          </select>
        </div>
        {value.coverage === "partial" ? (
          <div>
            <label className="label" htmlFor="bill-covered">
              Amount they pay
            </label>
            <input
              id="bill-covered"
              className="input"
              type="number"
              inputMode="decimal"
              min={0}
              step="0.01"
              value={value.coveredAmount ?? ""}
              onChange={(e) => onChange({ ...value, coveredAmount: e.target.value === "" ? null : Number(e.target.value) })}
            />
          </div>
        ) : null}
      </div>
      {covered ? (
        <div>
          <label className="label" htmlFor="bill-covered-by">
            Who pays
          </label>
          <input id="bill-covered-by" className="input" value={value.coveredBy} onChange={(e) => onChange({ ...value, coveredBy: e.target.value })} />
          <p className="text-xs text-muted mt-1">What they pay is left out of your totals. The bill stays in the list.</p>
        </div>
      ) : null}
    </div>
  );
}

/** On a bill in the list: whose it is, and what someone else pays. */
export function BillHouseholdBadges({ bill }: { bill: Bill }) {
  const people = usePeople();
  const person = people.length > 1 ? people.find((p) => p.id === bill.personUserId)?.name : undefined;
  const by = bill.coveredBy || "someone else";
  const cover = bill.coverage === "full" ? `Paid by ${by}` : bill.coverage === "partial" ? `${formatUsd(bill.coveredAmount ?? 0)} paid by ${by}` : undefined;
  return (
    <>
      {[person, cover].map((text) =>
        text ? (
          <span key={text} className="text-xs px-2 py-0.5 rounded-pill bg-surfaceVariant text-muted">
            {text}
          </span>
        ) : null,
      )}
    </>
  );
}
