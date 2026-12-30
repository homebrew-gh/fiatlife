import { useState } from "react";
import { uploadFile } from "../../lib/files";
import { FILING_STATUS_LABELS, type FilingStatus } from "../../lib/tax";
import { saveTaxYear, type TaxFileRole, type TaxYear } from "../../lib/taxYears";

const W2_FIELDS = [
  ["wages", "Wages (box 1)"],
  ["federalWithheld", "Federal tax withheld (box 2)"],
  ["socialSecurity", "Social Security tax (box 4)"],
  ["medicare", "Medicare tax (box 6)"],
  ["stateWithheld", "State tax withheld (box 17)"],
] as const;
const RETURN_FIELDS = [
  ["agi", "Adjusted gross income"],
  ["taxableIncome", "Taxable income"],
  ["totalTax", "Total tax"],
  ["federalWithheld", "Federal tax withheld"],
] as const;

type W2Text = { key: string; employer: string } & Record<(typeof W2_FIELDS)[number][0], string>;
const shown = (n: number) => (n === 0 ? "" : n.toFixed(2));
const newW2 = (): W2Text => ({ key: crypto.randomUUID(), employer: "", wages: "", federalWithheld: "", socialSecurity: "", medicare: "", stateWithheld: "" });

/** Type in a year's W-2s, or its finished return, with the papers attached. Both save the whole year. */
export function TaxYearSheet({ kind, value, shareWith, onClose, onSaved }: { kind: "w2" | "return"; value: TaxYear; shareWith: boolean; onClose: () => void; onSaved: (y: TaxYear) => void }) {
  const done = value.finished;
  const [w2s, setW2s] = useState<W2Text[]>(() =>
    value.w2s.length > 0
      ? value.w2s.map((w) => ({ key: crypto.randomUUID(), employer: w.employer, wages: shown(w.wages), federalWithheld: shown(w.federalWithheld), socialSecurity: shown(w.socialSecurity), medicare: shown(w.medicare), stateWithheld: shown(w.stateWithheld) }))
      : [newW2()],
  );
  const [status, setStatus] = useState<FilingStatus | "">(done?.filingStatus ?? "");
  const [figures, setFigures] = useState({ agi: done ? done.agi.toFixed(2) : "", taxableIncome: done ? done.taxableIncome.toFixed(2) : "", totalTax: done ? done.totalTax.toFixed(2) : "", federalWithheld: done ? done.federalWithheld.toFixed(2) : "" });
  const [owed, setOwed] = useState((done?.refund ?? 0) < 0);
  const [result, setResult] = useState(done ? Math.abs(done.refund).toFixed(2) : "");
  const [files, setFiles] = useState(value.files);
  const [shared, setShared] = useState(value.shared);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const attach = async (role: TaxFileRole, file: File | undefined) => {
    if (!file) return;
    setBusy(true);
    setError(null);
    try {
      const sha256 = await uploadFile(file);
      setFiles((l) => (l.some((f) => f.role === role && f.sha256 === sha256) ? l : [...l, { role, sha256, name: file.name }]));
    } catch (e) {
      setError((e as Error).message);
    } finally {
      setBusy(false);
    }
  };
  const save = async (next: TaxYear) => {
    setBusy(true);
    setError(null);
    try {
      onSaved(await saveTaxYear({ ...next, files, shared }));
    } catch (e) {
      setError((e as Error).message);
      setBusy(false);
    }
  };
  const submit = (e: React.FormEvent) => {
    e.preventDefault();
    const num = (t: string) => Number(t.trim() || "0");
    if (kind === "w2") {
      void save({ ...value, w2s: w2s.map((w) => ({ employer: w.employer, wages: num(w.wages), federalWithheld: num(w.federalWithheld), socialSecurity: num(w.socialSecurity), medicare: num(w.medicare), stateWithheld: num(w.stateWithheld) })) });
    } else {
      if (!status) return setError("Choose the filing status on the return.");
      void save({ ...value, finished: { filingStatus: status, agi: num(figures.agi), taxableIncome: num(figures.taxableIncome), totalTax: num(figures.totalTax), federalWithheld: num(figures.federalWithheld), refund: num(result) * (owed ? -1 : 1) } });
    }
  };
  const remove = () => {
    if (!window.confirm(kind === "w2" ? `Remove your ${value.year} W-2 and its files?` : `Remove your ${value.year} tax return and its files?`)) return;
    const keep = files.filter((f) => (kind === "w2" ? f.role !== "w2" : f.role === "w2"));
    setBusy(true);
    saveTaxYear({ ...value, ...(kind === "w2" ? { w2s: [] } : { finished: null }), files: keep, shared: value.shared }).then(onSaved, (e: Error) => {
      setError(e.message);
      setBusy(false);
    });
  };

  const picker = (role: TaxFileRole, label: string) => (
    <div className="space-y-2">
      {files.filter((f) => f.role === role).map((f) => (
        <div key={f.sha256} className="flex items-center justify-between gap-2 card-quiet p-3">
          <span className="text-sm truncate">{f.name}</span>
          <button type="button" className="btn-ghost text-xs shrink-0" aria-label={`Remove ${f.name}`} onClick={() => setFiles(files.filter((x) => x !== f))}>Remove</button>
        </div>
      ))}
      <label className="btn-ghost text-sm inline-block cursor-pointer focus-within:outline focus-within:outline-2">
        {label}
        <input type="file" className="sr-only" accept="application/pdf,image/*" disabled={busy} onChange={(e) => { void attach(role, e.target.files?.[0]); e.target.value = ""; }} />
      </label>
    </div>
  );
  const amount = (id: string, label: string, text: string, set: (t: string) => void, required = false, min: number | "any" = 0) => (
    <div key={id}>
      <label className="label" htmlFor={id}>{label}</label>
      <input id={id} className="input money" type="number" inputMode="decimal" step="0.01" min={min === "any" ? undefined : min} required={required} value={text} onChange={(e) => set(e.target.value)} />
    </div>
  );

  return (
    <div className="modal-overlay fixed inset-0 z-50 flex items-end sm:items-center justify-center p-4" role="dialog" aria-modal="true" aria-labelledby="tax-year-title">
      <div className="card w-full max-w-md p-5 max-h-[92vh] overflow-y-auto">
        <h2 id="tax-year-title" className="page-title text-xl">{value.year} {kind === "w2" ? "W-2" : "Tax Return"}</h2>
        <p className="text-muted text-sm mt-1">{kind === "w2" ? "Copy the figures from your W-2. One for each employer." : "Copy these from your finished federal return, Form 1040."}</p>
        <form className="mt-4 space-y-4" onSubmit={submit}>
          {kind === "w2" ? (
            <>
              {w2s.map((w, i) => {
                const set = (edit: Partial<W2Text>) => setW2s(w2s.map((x) => (x.key === w.key ? { ...x, ...edit } : x)));
                return (
                  <fieldset key={w.key} className="space-y-3">
                    <div>
                      <label className="label" htmlFor={`employer-${i}`}>Employer</label>
                      <input id={`employer-${i}`} className="input" maxLength={200} value={w.employer} onChange={(e) => set({ employer: e.target.value })} />
                    </div>
                    <div className="grid gap-3 sm:grid-cols-2">{W2_FIELDS.map(([k, label]) => amount(`${k}-${i}`, label, w[k], (t) => set({ [k]: t }), k === "wages"))}</div>
                    {w2s.length > 1 ? <button type="button" className="text-sm text-muted hover:text-error" onClick={() => setW2s(w2s.filter((x) => x.key !== w.key))}>Remove this W-2</button> : null}
                  </fieldset>
                );
              })}
              <button type="button" className="btn-ghost text-sm" onClick={() => setW2s([...w2s, newW2()])}>Add another W-2</button>
              {picker("w2", "Attach the W-2")}
            </>
          ) : (
            <>
              <div>
                <label className="label" htmlFor="return-status">Filing status</label>
                <select id="return-status" className="input" required value={status} onChange={(e) => setStatus(e.target.value as FilingStatus)}>
                  <option value="" disabled>Choose…</option>
                  {(Object.keys(FILING_STATUS_LABELS) as FilingStatus[]).map((s) => <option key={s} value={s}>{FILING_STATUS_LABELS[s]}</option>)}
                </select>
              </div>
              <div className="grid gap-3 sm:grid-cols-2">
                {RETURN_FIELDS.map(([k, label]) => amount(`return-${k}`, label, figures[k], (t) => setFigures({ ...figures, [k]: t }), true, k === "agi" ? "any" : 0))}
                <div>
                  <label className="label" htmlFor="return-way">Result</label>
                  <select id="return-way" className="input" value={owed ? "owed" : "refund"} onChange={(e) => setOwed(e.target.value === "owed")}>
                    <option value="refund">Refund</option>
                    <option value="owed">Amount owed</option>
                  </select>
                </div>
                {amount("return-result", owed ? "Amount owed" : "Refund", result, setResult, true)}
              </div>
              {picker("tax_return", "Attach the federal return")}
              {picker("state_return", "Attach a state return")}
              <p className="text-xs text-muted">Kept on your own server and in its backups. A return holds Social Security numbers, so keep those backups safe. Agents can&apos;t read it.</p>
            </>
          )}
          {shareWith ? (
            <label className="flex items-start gap-2 text-sm">
              <input type="checkbox" className="accent-accent h-4 w-4 mt-0.5" checked={shared} onChange={(e) => setShared(e.target.checked)} />
              <span>Let the rest of my household see my {value.year} W-2 and tax return, with their files</span>
            </label>
          ) : null}
          {error ? <p className="text-sm text-error" role="alert">{error}</p> : null}
          <div className="flex gap-2 pt-2">
            <button type="button" className="btn-ghost flex-1" onClick={onClose}>Cancel</button>
            <button type="submit" className="btn-primary flex-1" disabled={busy}>Save</button>
          </div>
          {(kind === "w2" ? value.w2s.length > 0 : done != null) ? <button type="button" className="text-sm text-muted hover:text-error" disabled={busy} onClick={remove}>Remove {kind === "w2" ? "W-2" : "tax return"}</button> : null}
        </form>
      </div>
    </div>
  );
}
