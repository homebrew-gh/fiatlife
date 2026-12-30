import { useState } from "react";
import { formatUsd } from "../../lib/format";
import { useOptionalNotices } from "../../lib/notices";
import { FILING_STATUS_LABELS, figuresFor, taxPart, type FilingStatus, type TaxFigures } from "../../lib/tax";
import { compareFigures, discardTaxFigures, saveTaxFigures, stateRateFor, withProposal, type FigureLine, type FigureSource, type FiguresOnServer, type ProposedFigures, type SavedFigures } from "../../lib/taxFigures";
import { DataTable, Panel } from "../ui";

const STATUSES = Object.keys(FILING_STATUS_LABELS) as FilingStatus[];
const show = (l: FigureLine, n: number) => (l.percent ? `${n}%` : l.label === "Number of brackets" ? String(n) : formatUsd(n));

function Sources({ list }: { list: FigureSource[] }) {
  if (list.length === 0) return null;
  return (
    <p className="text-sm text-muted">
      From{" "}
      {list.map((s, i) => (
        <span key={s.url}>
          {i > 0 ? ", " : ""}
          <a className="text-accent hover:underline" href={s.url} target="_blank" rel="noopener noreferrer">{s.title ?? new URL(s.url).hostname}</a>
          {s.title ? ` (${new URL(s.url).hostname})` : ""}
        </span>
      ))}
    </p>
  );
}

type Props = { server: FiguresOnServer; status: FilingStatus; state: string; onChanged: () => Promise<void> };

/** Tax figures an agent looked up. Nothing is worked out from them until a person uses them. */
export function TaxFiguresToReview(props: Props) {
  return props.server.waiting.map((p) => <Proposal key={p.id} p={p} {...props} />);
}

function Proposal({ p, server, status, state, onChanged }: Props & { p: ProposedFigures }) {
  const { notify } = useOptionalNotices();
  const [all, setAll] = useState(false);
  const [editing, setEditing] = useState(false);
  const [busy, setBusy] = useState(false);
  const have = server.years.find((y) => y.year === p.year);
  const lines = compareFigures(p.year, p.figures);
  // An odd one shows whoever it is for.
  const shown = lines.filter((l) => all || l.odd || l.status == null || l.status === status);
  const odd = lines.filter((l) => l.odd).length;
  const run = async (what: () => Promise<unknown>, done: string) => {
    setBusy(true);
    try {
      await what();
      notify(done, "success");
    } catch (e) {
      notify((e as Error).message, "error");
    }
    await onChanged();
    setBusy(false);
  };
  return (
    <>
      <Panel title={`${p.year} tax figures to review`} note={`${p.from ? `Looked up by ${p.from}. ` : ""}They count once you use them.`}>
        {p.message ? <p className="notice-panel p-3 text-sm">{p.message}</p> : null}
        {odd > 0 ? <p className="text-sm text-error">{odd === 1 ? "1 figure moves" : `${odd} figures move`} more than usual. Check {odd === 1 ? "it" : "them"} against the source.</p> : null}
        <DataTable label={`${p.year} tax figures`} columns={[{ label: "" }, { label: "Year before", num: true }, { label: String(p.year), num: true }, { label: "Change", num: true }]}>
          {shown.map((l) => (
            <tr key={`${l.status}-${l.label}`}>
              <td>
                {l.label}
                {l.status && (all || l.status !== status) ? <span className="block text-xs text-muted">{FILING_STATUS_LABELS[l.status]}</span> : null}
              </td>
              <td className="num text-muted">{show(l, l.was)}</td>
              <td className="num font-semibold">{show(l, l.now)}</td>
              <td className={`num ${l.odd ? "font-semibold text-error" : "text-muted"}`}>{change(l)}</td>
            </tr>
          ))}
        </DataTable>
        {all || lines.length > shown.length ? (
          <button type="button" className="self-start text-sm text-accent hover:underline" onClick={() => setAll(!all)}>{all ? `Show only ${FILING_STATUS_LABELS[status].toLowerCase()}` : "Show every filing status"}</button>
        ) : null}
        <Sources list={p.sources} />
        <div className="flex flex-wrap gap-2 justify-end">
          <button type="button" className="btn-ghost text-sm" disabled={busy} onClick={() => { if (window.confirm(`Discard these ${p.year} tax figures?`)) void run(() => discardTaxFigures(p.id), "Discarded"); }}>Discard</button>
          <button type="button" className="btn-ghost text-sm" disabled={busy} onClick={() => setEditing(true)}>Edit</button>
          <button type="button" className="btn-primary text-sm" disabled={busy} onClick={() => void run(() => saveTaxFigures(have, withProposal(have, p), p.id), `Using the ${p.year} tax figures`)}>Use these</button>
        </div>
      </Panel>
      {editing ? <TaxFiguresSheet server={server} state={state} year={p.year} proposal={p} onClose={() => setEditing(false)} onSaved={async () => { setEditing(false); await onChanged(); }} /> : null}
    </>
  );
}

function change(l: FigureLine): string {
  if (l.now === l.was) return "Same";
  const sign = l.now > l.was ? "+" : "-";
  if (l.percent) return `${sign}${Math.abs(Math.round((l.now - l.was) * 1e4) / 1e4)} points`;
  return l.was > 0 ? `${sign}${((Math.abs(l.now - l.was) / l.was) * 100).toFixed(1)}%` : "New";
}

type Text = { tops: Record<FilingStatus, string[]>; deduction: Record<FilingStatus, string>; wageBase: string; stateRate: string };

/** A year's figures in the form: only what is known for that year, never the year before's. */
function textOf(f: TaxFigures, rates: readonly number[], stateRate: number | null): Text {
  const by = <T,>(g: (s: FilingStatus) => T) => Object.fromEntries(STATUSES.map((s) => [s, g(s)])) as Record<FilingStatus, T>;
  return {
    tops: by((s) => rates.slice(1).map((_, i) => String(f.brackets?.upTo[s][i] ?? ""))),
    deduction: by((s) => String(f.standardDeduction?.[s] ?? "")),
    wageBase: String(f.socialSecurityWageBase ?? ""),
    stateRate: String(stateRate ?? ""),
  };
}

/** Type in or correct a year's figures. */
export function TaxFiguresSheet({ server, state, year: first, proposal, onClose, onSaved }: { server: FiguresOnServer; state: string; year: number; proposal?: ProposedFigures; onClose: () => void; onSaved: () => Promise<void> }) {
  const [year, setYear] = useState(first);
  const next = new Date().getFullYear() + 1;
  const years = [...new Set([first, next, next - 1, next - 2])].sort((a, b) => b - a);
  return (
    <div className="modal-overlay fixed inset-0 z-50 flex items-end sm:items-center justify-center p-4" role="dialog" aria-modal="true" aria-labelledby="tax-figures-title">
      <div className="card w-full max-w-3xl p-5 max-h-[92vh] overflow-y-auto">
        <h2 id="tax-figures-title" className="page-title text-xl">{year} Tax Figures</h2>
        <p className="text-muted text-sm mt-1">What paychecks and the federal estimate are worked out from. Leave out what isn&apos;t published yet, and the last year&apos;s is used.</p>
        {proposal ? null : (
          <div className="mt-4 max-w-40">
            <label className="label" htmlFor="figures-year">Tax year</label>
            <select id="figures-year" className="input" value={year} onChange={(e) => setYear(Number(e.target.value))}>
              {years.map((y) => <option key={y} value={y}>{y}</option>)}
            </select>
          </div>
        )}
        <FiguresForm key={year} have={server.years.find((y) => y.year === year)} state={state} year={year} proposal={proposal} onClose={onClose} onSaved={onSaved} />
      </div>
    </div>
  );
}

function FiguresForm({ have, state, year, proposal, onClose, onSaved }: { have: SavedFigures | undefined; state: string; year: number; proposal?: ProposedFigures; onClose: () => void; onSaved: () => Promise<void> }) {
  const base = proposal ? withProposal(have, proposal) : { year, figures: have?.figures ?? {}, sources: have?.sources ?? [] };
  const known: TaxFigures = { ...figuresFor(year), ...base.figures };
  const rates = known.brackets?.rates ?? taxPart("brackets", year).value.rates;
  const [text, setText] = useState(() => textOf(known, rates, state ? (known.stateRates?.[state] ?? stateRateFor(state, year)) : null));
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const submit = async (e: React.FormEvent) => {
    e.preventDefault();
    const figures: TaxFigures = {};
    const tops = STATUSES.flatMap((s) => text.tops[s]);
    const deductions = STATUSES.map((s) => text.deduction[s]);
    if (tops.some(Boolean) && !tops.every(Boolean)) return setError("Fill in every bracket, for each filing status, or leave them all empty.");
    if (deductions.some(Boolean) && !deductions.every(Boolean)) return setError("Fill in the standard deduction for each filing status, or leave them all empty.");
    const by = <T,>(g: (s: FilingStatus) => T) => Object.fromEntries(STATUSES.map((s) => [s, g(s)])) as Record<FilingStatus, T>;
    if (tops.every(Boolean)) figures.brackets = { rates, upTo: by((s) => text.tops[s].map(Number)) };
    if (deductions.every(Boolean)) figures.standardDeduction = by((s) => Number(text.deduction[s]));
    if (text.wageBase) figures.socialSecurityWageBase = Number(text.wageBase);
    const states = { ...base.figures.stateRates };
    if (state) {
      if (!text.stateRate) delete states[state];
      else if (states[state] != null || Number(text.stateRate) !== stateRateFor(state, year)) states[state] = Number(text.stateRate);
    }
    if (Object.keys(states).length > 0) figures.stateRates = states;
    setBusy(true);
    setError(null);
    try {
      await saveTaxFigures(have, { ...base, figures }, proposal?.id);
      await onSaved();
    } catch (x) {
      setError((x as Error).message);
      setBusy(false);
    }
  };
  const field = (label: string, value: string, set: (t: string) => void, step = "0.01") => (
    <input className="input money text-right min-w-28 py-1" type="number" inputMode="decimal" min={0} step={step} aria-label={label} value={value} onChange={(e) => set(e.target.value)} />
  );

  return (
    <form className="mt-4 space-y-4" onSubmit={(e) => void submit(e)}>
      <DataTable label={`${year} federal brackets`} columns={[{ label: "Taxable income up to" }, ...STATUSES.map((s) => ({ label: FILING_STATUS_LABELS[s] }))]}>
        {rates.slice(0, -1).map((r, i) => (
          <tr key={r}>
            <td className="whitespace-nowrap">{r}% bracket</td>
            {STATUSES.map((s) => <td key={s}>{field(`${r}% bracket, ${FILING_STATUS_LABELS[s]}`, text.tops[s][i]!, (t) => setText({ ...text, tops: { ...text.tops, [s]: text.tops[s].map((x, n) => (n === i ? t : x)) } }))}</td>)}
          </tr>
        ))}
        <tr>
          <td>Standard deduction</td>
          {STATUSES.map((s) => <td key={s}>{field(`Standard deduction, ${FILING_STATUS_LABELS[s]}`, text.deduction[s], (t) => setText({ ...text, deduction: { ...text.deduction, [s]: t } }))}</td>)}
        </tr>
      </DataTable>
      <div className="grid gap-3 sm:grid-cols-2">
        <label className="label">Social Security wage limit{field("Social Security wage limit", text.wageBase, (wageBase) => setText({ ...text, wageBase }))}</label>
        {state ? <label className="label">{state} income tax, %{field(`${state} income tax, %`, text.stateRate, (stateRate) => setText({ ...text, stateRate }), "0.0001")}</label> : null}
      </div>
      <Sources list={base.sources} />
      {error ? <p className="text-sm text-error" role="alert">{error}</p> : null}
      <div className="flex gap-2 pt-2">
        <button type="button" className="btn-ghost flex-1" onClick={onClose}>Cancel</button>
        <button type="submit" className="btn-primary flex-1" disabled={busy}>{proposal ? "Save and use" : "Save"}</button>
      </div>
    </form>
  );
}
