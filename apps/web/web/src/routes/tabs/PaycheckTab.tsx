import { useCallback, useEffect, useMemo, useState } from "react";
import { SplitBar } from "../../components/charts/SplitBar";
import { dayName } from "../../components/networth/NetWorthChart";
import { HouseholdPay } from "../../components/paycheck/HouseholdPay";
import { LogPaycheckSheet } from "../../components/paycheck/LogPaycheckSheet";
import { YearOfPay } from "../../components/paycheck/PayCharts";
import { PaychecksToReview } from "../../components/paycheck/PaychecksToReview";
import { PaySetup } from "../../components/paycheck/PaySetup";
import { TaxFiguresSheet, TaxFiguresToReview } from "../../components/paycheck/TaxFigures";
import { FinishYearCard, YearEnd } from "../../components/paycheck/YearEnd";
import { DataTable, EmptyState, ErrorBanner, PageHeader, Panel, Slider, StatList } from "../../components/ui";
import { depositTotals, fillDeposits, GOES_TO_LABELS, isSaved, placeOf, usualDeposits } from "../../lib/deposits";
import { formatUsd } from "../../lib/format";
import { overtimeTaxBack, paydaysInYear, retirementPercent, tryPay, type PayTrial } from "../../lib/payModel";
import {
  PAY_FREQUENCY_LABELS,
  PAY_TYPE_LABELS,
  PERIODS_PER_YEAR,
  applyInferredPayRatesToConfig,
  canDetectMissingPaychecks,
  effectiveRateAt,
  entryEarnings,
  entryOvertimeHours,
  entryPostTax,
  entryPreTax,
  entryTaxes,
  isBonusCheck,
  isTaxSetupIncomplete,
  lineItemsFromCalculation,
  logsForYear,
  missingPaydaysForYear,
  projectFederalTaxReturn,
  summarizeYtd,
  type PaycheckLogEntry,
  type SalaryConfig,
  type YtdBreakdownLine,
  type YtdSummary,
} from "../../lib/salary";
import { useSalaryData } from "../../lib/salaryData";
import { FILING_STATUS_LABELS, taxTableYear } from "../../lib/tax";
import { closeYear, emptyTaxYear, isClosed, listTaxYears, reopenYear, returnFor, yearToFinish, type FinishedReturn, type TaxYear } from "../../lib/taxYears";
import { loadTaxFigures, type FiguresOnServer } from "../../lib/taxFigures";
import { usePlaces } from "../../lib/useAccounts";
import { useNow } from "../../lib/useNow";
import { usePeople, useView } from "../../lib/view";
import { useHousehold } from "../../server/SessionContext";

export function PaycheckTab() {
  const { person, mine, othersPay } = useView();
  // Side by side says nothing when nobody else shares their pay.
  const alone = person == null && othersPay.every((o) => o.pay == null);
  return mine || alone ? <MyPaycheck /> : <HouseholdPay review={person == null ? <PaychecksToReview /> : null} />;
}

/** The year whose "Finish" card was hidden in this browser. */
const HIDDEN_YEAR = "fiatlife.hiddenFinishYear";

const hasRate = (c: SalaryConfig) => c.hourlyRate > 0 || (c.annualSalary ?? 0) > 0;

function MyPaycheck() {
  const salary = useSalaryData();
  const { config, calculation, annualProjection, setConfig, recalculate } = salary;
  const now = useNow();
  const thisYear = new Date(now).getFullYear();
  const [year, setYear] = useState(thisYear);
  const [setup, setSetup] = useState(false);
  const [overtimeForward, setOvertimeForward] = useState(true);
  // The paycheck being logged: an existing one, or a payday to start from.
  const [logging, setLogging] = useState<{ entry?: PaycheckLogEntry; day?: number } | null>(null);
  const [refreshing, setRefreshing] = useState(false);
  const { me: profile, household } = useHousehold();
  const readOnly = household.role === "reader";
  const people = usePeople();
  const [taxYears, setTaxYears] = useState<TaxYear[] | null>(null);
  const [taxError, setTaxError] = useState<string | null>(null);
  const [figures, setFigures] = useState<FiguresOnServer | null>(null);
  const [figuresError, setFiguresError] = useState<string | null>(null);
  const [editingFigures, setEditingFigures] = useState<number | null>(null);
  const [hidden, setHidden] = useState(() => Number(localStorage.getItem(HIDDEN_YEAR)));

  const loadTaxYears = useCallback(async () => {
    try {
      setTaxYears(await listTaxYears());
      setTaxError(null);
    } catch (e) {
      setTaxError((e as Error).message);
    }
  }, []);
  useEffect(() => void loadTaxYears(), [loadTaxYears]);

  const loadFigures = useCallback(async () => {
    try {
      setFigures(await loadTaxFigures());
      setFiguresError(null);
    } catch (e) {
      setFiguresError((e as Error).message);
    }
    recalculate();
  }, [recalculate]);
  // Also on coming back to the page, since an agent works somewhere else.
  useEffect(() => {
    void loadFigures();
    const again = () => void loadFigures();
    window.addEventListener("focus", again);
    return () => window.removeEventListener("focus", again);
  }, [loadFigures]);

  const logs = useMemo(() => logsForYear(config, year), [config, year]);
  const missing = useMemo(() => missingPaydaysForYear(config, year, now), [config, year, now]);
  const ytd = useMemo(
    () => summarizeYtd(config, calculation, annualProjection, year, now, { projectOvertimeForward: overtimeForward }),
    [config, calculation, annualProjection, year, now, overtimeForward],
  );

  // Raises are read from the year's paychecks.
  const signature = logs.map((l) => `${l.id}:${l.payDate}:${l.grossPay}:${isBonusCheck(l)}`).join("|");
  useEffect(() => {
    setConfig((current) => {
      const next = applyInferredPayRatesToConfig(current, year);
      const same =
        JSON.stringify(next.payRateHistory ?? []) === JSON.stringify(current.payRateHistory ?? []) &&
        next.hourlyRate === current.hourlyRate &&
        next.annualSalary === current.annualSalary &&
        next.standardHoursPerPeriod === current.standardHoursPerPeriod &&
        next.payType === current.payType;
      return same ? current : next;
    });
  }, [year, signature, setConfig]);

  const onRefresh = async () => {
    setRefreshing(true);
    try {
      await Promise.all([salary.reload(), loadTaxYears(), loadFigures()]);
    } finally {
      setRefreshing(false);
    }
  };
  const onSaveLog = async (entry: PaycheckLogEntry) => {
    // False, not left out: a field left out keeps what the server has.
    const typed = { ...entry, autoGenerated: false };
    try {
      if (logging?.entry) await salary.updatePaycheckLog(typed);
      else await salary.addPaycheckLog(typed);
      setLogging(null);
    } catch {
      // The banner shows why.
    }
  };

  const empty = !hasRate(config) && (config.paycheckLog ?? []).length === 0;
  const hasLogs = logs.length > 0;
  const bonuses = logs.filter(isBonusCheck).length;
  const closed = isClosed(config, year);
  const unfinished = yearToFinish(config, now);
  const mine = taxYears && (taxYears.find((y) => y.owner === profile.id && y.year === year) ?? emptyTaxYear(year));
  const finished = returnFor(taxYears ?? [], profile.id, year)?.finished ?? null;
  const setClosed = (close: boolean) => {
    if (close && !window.confirm(`Close ${year}? Its paychecks can't be changed unless you reopen it.`)) return;
    setConfig((c) => (close ? closeYear(c, year) : reopenYear(c, year)));
  };
  return (
    <div className="space-y-5">
      <PageHeader
        title={setup ? "Pay setup" : "Paycheck"}
        description={setup ? "What your paychecks are worked out from. Changes save as you make them." : empty ? "What you're paid, and what's taken out." : `${PAY_TYPE_LABELS[config.payType]}, paid ${PAY_FREQUENCY_LABELS[config.payFrequency].toLowerCase()}.`}
        refreshing={refreshing}
        onRefresh={setup ? undefined : () => void onRefresh()}
        actions={
          setup ? (
            <button type="button" className="btn-primary text-sm" onClick={() => setSetup(false)}>Done</button>
          ) : (
            <>
              <button type="button" className="btn-ghost text-sm" onClick={() => setSetup(true)}>Pay setup</button>
              <button type="button" className="btn-primary text-sm" onClick={() => setLogging({})}>Log paycheck</button>
            </>
          )
        }
      />
      {salary.loading ? <p className="text-muted text-sm">Loading paycheck data…</p> : null}
      {salary.error ? <ErrorBanner message={salary.error} /> : null}

      {taxError ? <ErrorBanner message={`Your W-2s and tax returns didn't load. ${taxError}`} /> : null}

      {figuresError ? <ErrorBanner message={`Your saved tax figures didn't load, so the ones built in are used. ${figuresError}`} /> : null}

      {setup ? null : <PaychecksToReview />}
      {figures && !setup && !readOnly ? <TaxFiguresToReview server={figures} status={config.filingStatus} state={config.state.toUpperCase()} onChanged={loadFigures} /> : null}
      {!salary.loading && !setup && unfinished != null && year !== unfinished && hidden !== unfinished ? (
        <FinishYearCard
          year={unfinished}
          missing={missingPaydaysForYear(config, unfinished, now).length}
          onOpen={() => setYear(unfinished)}
          onHide={() => {
            localStorage.setItem(HIDDEN_YEAR, String(unfinished));
            setHidden(unfinished);
          }}
        />
      ) : null}

      {editingFigures != null && figures ? (
        <TaxFiguresSheet server={figures} state={config.state.toUpperCase()} year={editingFigures} onClose={() => setEditingFigures(null)} onSaved={async () => { setEditingFigures(null); await loadFigures(); }} />
      ) : null}

      {!salary.loading && setup ? <PaySetup year={year} /> : null}
      {!salary.loading && !setup && empty ? (
        <EmptyState title="No pay set up yet" description="Add your pay rate to see your take-home." action={<button type="button" className="btn-primary" onClick={() => setSetup(true)}>Add your pay</button>} />
      ) : null}
      {!salary.loading && !setup && !empty ? (
        <>
          {isTaxSetupIncomplete(config) ? (
            <p className="card-quiet p-4 text-sm">
              Taxes are rough until you choose your state.{" "}
              <button type="button" className="text-accent hover:underline" onClick={() => setSetup(true)}>Open pay setup</button>
            </p>
          ) : null}
          <div className="grid gap-5 lg:grid-cols-12">
            <div className="lg:col-span-7 xl:col-span-8 flex flex-col gap-5">
              <LatestPaycheck config={config} calculation={calculation} onOpen={(entry) => setLogging({ entry })} className="grow" />
              <TaxReturn config={config} ytd={ytd} year={year} finished={finished} onFigures={figures && !readOnly ? setEditingFigures : undefined} />
            </div>
            {hasRate(config) ? <WhatIf config={config} now={now} className="lg:col-span-5 xl:col-span-4" /> : null}

            <div className="lg:col-span-12 flex items-center gap-2 pt-1">
              <button type="button" className="btn-ghost text-sm py-1 px-3" aria-label="Year before" onClick={() => setYear(year - 1)}>‹</button>
              <h2 className="text-lg font-semibold tabular-nums">{year}</h2>
              <button type="button" className="btn-ghost text-sm py-1 px-3" aria-label="Year after" disabled={year >= thisYear} onClick={() => setYear(year + 1)}>›</button>
            </div>

            {year < thisYear && hasLogs ? (
              <YearEnd
                key={`end-${year}`}
                year={year}
                logs={logs}
                missing={missing}
                closed={closed}
                mine={mine}
                years={taxYears ?? []}
                me={profile.id}
                readOnly={readOnly}
                shareWith={people.length > 1}
                onSaved={(y) => setTaxYears((l) => [...(l ?? []).filter((x) => x.owner !== y.owner || x.year !== y.year), y])}
                onClose={() => setClosed(true)}
                onReopen={() => setClosed(false)}
                className="lg:col-span-12"
              />
            ) : null}

            <Panel title={`Every paycheck in ${year}`} className="lg:col-span-7 xl:col-span-8">
              <YearOfPay logs={logs} year={year} config={config} />
            </Panel>
            <Panel title={year === thisYear ? "So far" : "The year"} note={hasLogs ? `${ytd.paycheckCount} of ${ytd.scheduledPaychecksInYear} paychecks logged${bonuses > 0 ? `, and ${bonuses === 1 ? "a bonus check" : `${bonuses} bonus checks`}` : ""}` : "An estimate, with no paychecks logged"} className="lg:col-span-5 xl:col-span-4">
              <p className="flex flex-wrap items-baseline gap-x-3">
                <span className="text-3xl font-semibold tabular-nums">{formatUsd(ytd.netPay)}</span>
                <span className="text-muted">take-home</span>
              </p>
              <StatList
                rows={[
                  { label: "Gross", value: formatUsd(ytd.grossPay) },
                  { label: "Taxes", value: formatUsd(ytd.totalTaxes) },
                  { label: "Deductions", value: formatUsd(ytd.totalDeductions) },
                  ...(ytd.overtimeHours > 0 ? [{ label: "Overtime", value: `${ytd.overtimeHours.toFixed(1)} hours` }] : []),
                  ...(year === thisYear && ytd.remainingPaychecks > 0 ? [{ label: "Take-home by year end", value: formatUsd(ytd.annualNetTarget) }] : []),
                ]}
              />
              {year === thisYear && ytd.annualExtrapolation.averageOvertimeHoursPerPaycheck > 0 && ytd.remainingPaychecks > 0 ? (
                <label className="flex items-start gap-2 text-sm">
                  <input type="checkbox" className="accent-accent h-4 w-4 mt-0.5" checked={overtimeForward} onChange={(e) => setOvertimeForward(e.target.checked)} />
                  <span>Expect overtime to go on, {ytd.annualExtrapolation.averageOvertimeHoursPerPaycheck.toFixed(1)} hours a paycheck</span>
                </label>
              ) : null}
            </Panel>

            {hasLogs ? (
              <WherePayWent
                logs={logs}
                year={year}
                usual={config.directDeposits.length > 0}
                locked={closed}
                onSetup={() => setSetup(true)}
                onFill={(ids) => setConfig((c) => fillDeposits(c, ids))}
                className="lg:col-span-12"
              />
            ) : null}

            <PaycheckLog
              key={year}
              logs={logs}
              missing={missing}
              locked={closed}
              canGenerate={!closed && canDetectMissingPaychecks(config, year) && calculation.grossPay > 0}
              saving={salary.saving}
              onOpen={(entry) => setLogging({ entry })}
              onLog={(day) => setLogging({ day })}
              onDelete={(e) => {
                if (window.confirm(`Delete the ${dayName(e.payDate, true)} paycheck?`)) void salary.removePaycheckLog(e.id).catch(() => {});
              }}
              onGenerate={() => void salary.generateMissingPaycheckLogs(year).catch(() => {})}
              className="lg:col-span-12 xl:col-span-8"
            />
            <ComingUp config={config} now={now} className="lg:col-span-12 xl:col-span-4" />
            <YearInDetail ytd={ytd} year={year} open={year === thisYear && ytd.remainingPaychecks > 0} className="lg:col-span-12" />
          </div>
        </>
      ) : null}

      <LogPaycheckSheet
        key={logging?.entry?.id ?? logging?.day ?? "new"}
        open={logging != null}
        onClose={() => setLogging(null)}
        config={config}
        calculation={calculation}
        editing={logging?.entry ?? null}
        payDateHint={logging?.day ?? null}
        onSave={onSaveLog}
      />
    </div>
  );
}

const PLACE_COLORS = ["var(--fl-chart-1)", "var(--fl-chart-3)", "var(--fl-chart-2)", "var(--fl-chart-4)", "var(--fl-chart-5)"];

/** The year's take-home by where it was deposited. */
function WherePayWent({ logs, year, usual, locked, onSetup, onFill, className }: { logs: PaycheckLogEntry[]; year: number; usual: boolean; locked: boolean; onSetup: () => void; onFill: (ids: Set<string>) => void; className?: string }) {
  const places = usePlaces();
  const { places: totals, unrecorded, unassigned } = useMemo(() => depositTotals(logs, places), [logs, places]);
  const all = totals.reduce((s, p) => s + p.amount, 0) + unassigned;
  const saved = totals.filter((p) => isSaved(p.goesTo)).reduce((s, p) => s + p.amount, 0);
  const many = unrecorded.length;
  const main = totals.slice(0, PLACE_COLORS.length);
  const more = totals.slice(PLACE_COLORS.length).reduce((s, p) => s + p.amount, 0) + unassigned;
  return (
    <Panel title={`Where your pay went in ${year}`} className={className}>
      {all > 0 ? (
        <>
          {saved > 0 ? (
            <p className="flex flex-wrap items-baseline gap-x-3">
              <span className="text-3xl font-semibold tabular-nums">{formatUsd(saved)}</span>
              <span className="text-muted">sent straight to savings, investments and bitcoin, {Math.round((saved / all) * 100)}% of take-home</span>
            </p>
          ) : null}
          <SplitBar
            parts={[
              ...main.map((p, i) => ({ label: p.name.toLowerCase() === GOES_TO_LABELS[p.goesTo].toLowerCase() ? p.name : `${p.name} (${GOES_TO_LABELS[p.goesTo].toLowerCase()})`, value: p.amount, color: PLACE_COLORS[i]! })),
              { label: "Other", value: more, color: "var(--fl-chart-rest)" },
            ]}
          />
        </>
      ) : null}
      {many > 0 ? (
        <p className="text-sm text-muted">
          {all > 0 ? `${many === 1 ? "One paycheck doesn't" : `${many} paychecks don't`} say where the money went, so ${many === 1 ? "it isn't" : "they aren't"} counted here.` : "None of these paychecks say where the money went yet."}{" "}
          {locked ? null : usual ? (
            <button type="button" className="text-accent hover:underline" onClick={() => onFill(new Set(unrecorded.map((e) => e.id)))}>Use your usual split for {many === 1 ? "it" : "them"}</button>
          ) : (
            <button type="button" className="text-accent hover:underline" onClick={onSetup}>Add your usual split</button>
          )}
        </p>
      ) : null}
    </Panel>
  );
}

type Line = { label: string; amount: number; hours?: number };

function Lines({ title, lines }: { title: string; lines: Line[] }) {
  return (
    <div className="min-w-0">
      <p className="flex justify-between gap-2 border-b border-outline py-1.5 font-semibold">
        <span>{title}</span>
        <span className="font-mono tabular-nums">{formatUsd(lines.reduce((s, l) => s + l.amount, 0))}</span>
      </p>
      <ul className="divide-y divide-[var(--fl-chart-grid)] text-sm">
        {lines.map((l, i) => (
          <li key={i} className="flex justify-between gap-2 py-1.5">
            <span className="min-w-0 truncate" title={l.label}>{l.label}{l.hours ? <span className="text-muted">, {l.hours} h</span> : null}</span>
            <span className="font-mono tabular-nums">{formatUsd(l.amount)}</span>
          </li>
        ))}
      </ul>
    </div>
  );
}

/** The last paycheck logged, or the one to expect when none is. */
function LatestPaycheck({ config, calculation, onOpen, className }: { config: SalaryConfig; calculation: ReturnType<typeof useSalaryData>["calculation"]; onOpen: (e: PaycheckLogEntry) => void; className?: string }) {
  const last = (config.paycheckLog ?? []).reduce<PaycheckLogEntry | null>((a, e) => (!a || e.payDate > a.payDate ? e : a), null);
  const expected = last ? null : lineItemsFromCalculation(calculation, config.overtimeHours);
  const earnings: Line[] = last ? entryEarnings(last) : expected!.earnings;
  const taxes: Line[] = last ? entryTaxes(last) : expected!.taxes;
  const deductions: Line[] = last ? [...entryPreTax(last), ...entryPostTax(last)] : [...expected!.preTaxDeductions, ...expected!.postTaxDeductions];
  const net = last ? last.netPay : calculation.netPay;
  const gross = last ? last.grossPay : calculation.grossPay;
  const places = usePlaces();
  const deposits = last ? (last.deposits ?? []) : usualDeposits(config.directDeposits, net);
  const sum = (lines: Line[]) => lines.reduce((s, l) => s + l.amount, 0);
  return (
    <Panel title={last ? `${dayName(last.payDate, new Date(last.payDate).getFullYear() !== new Date().getFullYear())} ${isBonusCheck(last) ? "bonus check" : "paycheck"}` : "A paycheck, estimated"} right={last ? <button type="button" className="text-sm text-accent hover:underline" onClick={() => onOpen(last)}>Open {isBonusCheck(last) ? "bonus check" : "paycheck"}</button> : null} className={className}>
      <p className="flex flex-wrap items-baseline gap-x-3">
        <span className="text-3xl font-semibold tabular-nums">{formatUsd(net)}</span>
        <span className="text-muted">take-home from {formatUsd(gross)}</span>
      </p>
      <SplitBar
        parts={[
          { label: "Take-home", value: net, color: "var(--fl-chart-1)" },
          { label: "Taxes", value: sum(taxes), color: "var(--fl-chart-5)" },
          { label: "Deductions", value: sum(deductions), color: "var(--fl-chart-2)" },
        ]}
      />
      <div className="grid gap-x-7 gap-y-4 sm:grid-cols-3 pt-1">
        <Lines title="Gross" lines={earnings} />
        <Lines title="Taxes" lines={taxes} />
        <Lines title="Deductions" lines={deductions} />
      </div>
      {deposits.length > 0 ? (
        <p className="text-sm text-muted">{last ? "Went" : "Goes"} to {deposits.map((d) => `${placeOf(d, places).name} ${formatUsd(d.amount)}`).join(", ")}.</p>
      ) : null}
    </Panel>
  );
}

function WhatIf({ config, now, className }: { config: SalaryConfig; now: number; className?: string }) {
  const [trial, setTrial] = useState<PayTrial>({});
  const rate = useMemo(() => effectiveRateAt(config, now), [config, now]);
  const today = useMemo(() => tryPay(config, {}, now), [config, now]);
  const tried = useMemo(() => tryPay(config, trial, now), [config, trial, now]);
  const salaried = rate.payType === "SALARY";
  const pay = salaried ? rate.annualSalary : rate.hourlyRate;
  // The slider's ends stay put while it moves, on whole steps around today's pay.
  const step = salaried ? 500 : 0.25;
  const low = Math.floor((pay * 0.8) / step) * step;
  const high = Math.ceil((pay * 1.5) / step) * step;
  const preTax = retirementPercent(config.preTaxDeductions, today.grossPay);
  const afterTax = retirementPercent(config.postTaxDeductions, today.grossPay);
  const percent = (n: number) => `${Number(n.toFixed(1))}%`;
  const overtime = trial.overtime ?? config.overtimeHours;
  // A salary with no hourly rate says nothing about what an hour of overtime pays.
  const paysOvertime = rate.hourlyRate > 0;
  const back = overtimeTaxBack(config, tried, now);
  const diff = tried.netPay - today.netPay;
  const signed = (n: number) => `${n > 0.004 ? "+" : ""}${formatUsd(Math.abs(n) < 0.005 ? 0 : n)}`;
  const changed = Object.keys(trial).length > 0;
  return (
    <Panel title="What if" note="Nothing here is saved." right={changed ? <button type="button" className="text-sm text-accent hover:underline" onClick={() => setTrial({})}>Reset</button> : null} className={className}>
      <Slider id="try-rate" label={salaried ? "Salary" : "Hourly rate"} text={formatUsd(trial.rate ?? pay)} value={trial.rate ?? pay} min={low} max={high} step={step} onChange={(n) => setTrial((t) => ({ ...t, rate: n }))} />
      {paysOvertime ? <Slider id="try-overtime" label="Overtime a paycheck" text={`${overtime} h at ${config.overtimeMultiplier}×`} value={overtime} max={Math.max(40, config.overtimeHours)} step={1} onChange={(n) => setTrial((t) => ({ ...t, overtime: n }))} /> : null}
      <Slider id="try-401k" label="Pre-tax 401(k)" text={percent(trial.preTax401k ?? preTax)} value={trial.preTax401k ?? preTax} max={Math.max(25, Math.ceil(preTax))} step={0.5} onChange={(n) => setTrial((t) => ({ ...t, preTax401k: n }))} />
      <Slider id="try-roth" label="Roth 401(k)" text={percent(trial.afterTax401k ?? afterTax)} value={trial.afterTax401k ?? afterTax} max={Math.max(25, Math.ceil(afterTax))} step={0.5} onChange={(n) => setTrial((t) => ({ ...t, afterTax401k: n }))} />
      <StatList
        rows={[
          { label: "Take-home", value: formatUsd(tried.netPay) },
          { label: "Against your usual pay", value: signed(diff) },
          { label: "Over a year", detail: "If every paycheck were like this", value: signed(diff * PERIODS_PER_YEAR[config.payFrequency]) },
          { label: "Taxes withheld", value: formatUsd(tried.totalTaxes) },
          ...(back > 0.5 ? [{ label: "Overtime tax back when you file", detail: "About, for a year of this overtime", value: formatUsd(back) }] : []),
        ]}
      />
    </Panel>
  );
}

const FIRST_ROWS = 8;

function PaycheckLog({ logs, missing, locked, canGenerate, saving, onOpen, onLog, onDelete, onGenerate, className }: {
  logs: PaycheckLogEntry[];
  missing: number[];
  /** The year is closed: nothing here can be changed. */
  locked: boolean;
  canGenerate: boolean;
  saving: boolean;
  onOpen: (e: PaycheckLogEntry) => void;
  onLog: (day: number) => void;
  onDelete: (e: PaycheckLogEntry) => void;
  onGenerate: () => void;
  className?: string;
}) {
  const [all, setAll] = useState(false);
  const rows = [...missing.map((date) => ({ date, entry: null })), ...logs.map((entry) => ({ date: entry.payDate, entry }))].sort((a, b) => b.date - a.date);
  const shown = all ? rows : rows.slice(0, FIRST_ROWS);
  return (
    <Panel
      title="Paycheck log"
      note={missing.length > 0 ? `${missing.length} payday${missing.length === 1 ? "" : "s"} not logged` : undefined}
      right={missing.length > 0 && canGenerate ? <button type="button" className="btn-ghost text-sm" disabled={saving} onClick={onGenerate}>Fill in {missing.length} with estimates</button> : null}
      className={className}
    >
      {rows.length === 0 ? <p className="text-sm text-muted">Nothing logged this year.</p> : (
        <DataTable label="Paycheck log" columns={[{ label: "Payday" }, { label: "Overtime", num: true, wide: true }, { label: "Gross", num: true }, { label: "Taxes", num: true, wide: true }, { label: "Deductions", num: true, wide: true }, { label: "Take-home", num: true }, { label: "", num: true }]}>
          {shown.map(({ date, entry }) =>
            entry ? (
              <tr key={entry.id}>
                <td>
                  <button type="button" className="font-medium hover:underline" onClick={() => onOpen(entry)}>{dayName(date)}</button>
                  {isBonusCheck(entry) || entry.autoGenerated || entry.notes ? <span className="block text-xs text-muted">{[isBonusCheck(entry) ? "Bonus check" : "", entry.autoGenerated ? "Estimated" : "", entry.notes ?? ""].filter(Boolean).join(", ")}</span> : null}
                </td>
                <td className="num max-sm:hidden">{entryOvertimeHours(entry) || ""}</td>
                <td className="num">{formatUsd(entry.grossPay)}</td>
                <td className="num max-sm:hidden">{formatUsd(entry.totalTaxes ?? 0)}</td>
                <td className="num max-sm:hidden">{formatUsd((entry.totalPreTaxDeductions ?? 0) + (entry.totalPostTaxDeductions ?? 0))}</td>
                <td className="num font-semibold">{formatUsd(entry.netPay)}</td>
                <td className="text-right">{locked ? null : <button type="button" className="text-sm text-muted hover:text-error" aria-label={`Delete the ${dayName(date)} paycheck`} disabled={saving} onClick={() => onDelete(entry)}>Delete</button>}</td>
              </tr>
            ) : (
              <tr key={date}>
                <td className="font-medium">{dayName(date)}</td>
                <td className="text-muted max-sm:hidden" />
                <td className="text-muted text-right" >Not logged</td>
                <td className="max-sm:hidden" /><td className="max-sm:hidden" /><td />
                <td className="text-right">{locked ? null : <button type="button" className="text-sm text-accent hover:underline" aria-label={`Log the ${dayName(date)} paycheck`} onClick={() => onLog(date)}>Log</button>}</td>
              </tr>
            ),
          )}
        </DataTable>
      )}
      {rows.length > FIRST_ROWS ? <button type="button" className="text-sm text-accent hover:underline self-start" onClick={() => setAll(!all)}>{all ? "Show fewer" : `Show all ${rows.length}`}</button> : null}
    </Panel>
  );
}

/** "Dec, Jan, Jul 2027": the year once, after its last month, when it isn't this one. */
function monthList(months: Date[], thisYear: number): string {
  return months
    .map((d, i) => {
      const year = d.getFullYear();
      return d.toLocaleDateString("en-US", { month: "short", ...(year !== thisYear && months[i + 1]?.getFullYear() !== year ? { year: "numeric" } : {}) });
    })
    .join(", ");
}

const COUNT_WORDS = ["none", "one", "two", "three", "four", "five", "six"];

function ComingUp({ config, now, className }: { config: SalaryConfig; now: number; className?: string }) {
  const year = new Date(now).getFullYear();
  const [current, next] = useMemo(() => [paydaysInYear(config, year, now), paydaysInYear(config, year + 1, now)], [config, year, now]);
  const today = new Date(now).setHours(0, 0, 0, 0);
  const payday = [...current.days, ...next.days].find((d) => d >= today);
  if (payday == null) {
    return (
      <Panel title="Coming up" className={className}>
        <p className="text-sm text-muted">Add the first payday of the year in Pay setup to see what's coming.</p>
      </Panel>
    );
  }
  const extra = config.payFrequency === "WEEKLY" ? 5 : 3;
  const months = [
    ...current.extraMonths.filter((m) => m >= new Date(now).getMonth()).map((m) => new Date(year, m, 1)),
    ...next.extraMonths.map((m) => new Date(year + 1, m, 1)),
  ].slice(0, 3);
  return (
    <Panel title="Coming up" className={className}>
      <StatList
        rows={[
          { label: "Next payday", value: new Date(payday).toLocaleDateString("en-US", { weekday: "short", month: "short", day: "numeric" }) },
          { label: `Paychecks in ${year + 1}`, value: String(next.days.length) },
          ...(months.length > 0 && (config.payFrequency === "WEEKLY" || config.payFrequency === "BIWEEKLY")
            ? [{ label: `Months with ${COUNT_WORDS[extra]}`, value: monthList(months, year) }]
            : []),
        ]}
      />
    </Panel>
  );
}

function TaxReturn({ config, ytd, year, finished, onFigures }: { /** Opens a year's tax figures. */ onFigures?: (year: number) => void; config: SalaryConfig; ytd: YtdSummary; year: number; /** The real one, once it is added. */ finished: FinishedReturn | null }) {
  const r = useMemo(() => projectFederalTaxReturn(config, ytd.annualExtrapolation, year), [config, ytd, year]);
  if (finished) return <ReturnResult finished={finished} estimate={r} year={year} />;
  if (r.annualGross <= 0) return null;
  const table = taxTableYear(year);
  const back = r.refundOrBalance;
  return (
    <Panel title={`${year} federal return, estimated`} note={FILING_STATUS_LABELS[config.filingStatus]}>
      {/* With nothing recognized as withheld, the difference would only mislead. */}
      {r.federalWithheld > 0 ? (
        <p className="flex flex-wrap items-baseline gap-x-3">
          <span className="text-3xl font-semibold tabular-nums">{formatUsd(Math.abs(back))}</span>
          <span className="text-muted">{back >= 0 ? "refund" : "to pay"}</span>
        </p>
      ) : null}
      <div className="grid gap-x-8 sm:grid-cols-2">
        <StatList
          rows={[
            { label: "Wages after deductions", value: formatUsd(r.adjustedGrossIncome) },
            { label: "Standard deduction", value: formatUsd(r.standardDeduction) },
            ...(r.overtimeDeduction > 0 ? [{ label: "Overtime deduction", value: formatUsd(r.overtimeDeduction) }] : []),
          ]}
        />
        <StatList
          rows={[
            { label: "Taxable income", value: formatUsd(r.federalTaxableIncome) },
            { label: "Tax owed", value: formatUsd(r.estimatedFederalTaxOwed) },
            { label: "Withheld", value: r.federalWithheld > 0 ? formatUsd(r.federalWithheld) : "Not known" },
          ]}
        />
      </div>
      {r.paychecksMissingFederalLine > 0 ? (
        <p className="text-sm text-error">
          {r.paychecksMissingFederalLine} logged paycheck{r.paychecksMissingFederalLine === 1 ? " has" : "s have"} taxes with no line for federal income tax, so what was withheld is short here. Name the line "Federal income tax".
        </p>
      ) : null}
      <p className="text-xs text-muted">
        From your wages alone: no credits, other income or itemized deductions.{table !== year ? ` It uses ${table}'s tax figures, as ${year}'s aren't all in yet.` : ""}
        {onFigures ? <>{" "}<button type="button" className="text-accent hover:underline" onClick={() => onFigures(year)}>{table !== year ? `Add ${year}'s` : `${year} tax figures`}</button></> : null}
      </p>
    </Panel>
  );
}

/** What the finished return says, beside what was estimated from the paychecks. */
function ReturnResult({ finished: f, estimate: e, year }: { finished: FinishedReturn; estimate: ReturnType<typeof projectFederalTaxReturn>; year: number }) {
  const outcome = (n: number) => `${formatUsd(Math.abs(n))} ${n >= 0 ? "refund" : "owed"}`;
  const rows: [string, string, string][] = [
    ["Adjusted gross income", formatUsd(f.agi), formatUsd(e.adjustedGrossIncome)],
    ["Taxable income", formatUsd(f.taxableIncome), formatUsd(e.federalTaxableIncome)],
    ["Total tax", formatUsd(f.totalTax), formatUsd(e.estimatedFederalTaxOwed)],
    ["Withheld", formatUsd(f.federalWithheld), e.federalWithheld > 0 ? formatUsd(e.federalWithheld) : "Not known"],
    ["Result", outcome(f.refund), e.federalWithheld > 0 ? outcome(e.refundOrBalance) : "Not known"],
  ];
  return (
    <Panel title={`${year} federal return`} note={FILING_STATUS_LABELS[f.filingStatus]}>
      <p className="flex flex-wrap items-baseline gap-x-3">
        <span className="text-3xl font-semibold tabular-nums">{formatUsd(Math.abs(f.refund))}</span>
        <span className="text-muted">{f.refund >= 0 ? "refund" : "owed"}</span>
      </p>
      {e.annualGross > 0 ? (
        <>
          <DataTable label={`${year} return and estimate`} columns={[{ label: "" }, { label: "Your return", num: true }, { label: "Estimate", num: true }]}>
            {rows.map(([label, real, guess]) => <tr key={label}><td>{label}</td><td className="num font-semibold">{real}</td><td className="num text-muted">{guess}</td></tr>)}
          </DataTable>
          <p className="text-xs text-muted">The estimate is from your wages alone: no credits, other income or itemized deductions{f.filingStatus === "MARRIED_FILING_JOINTLY" ? ", and nothing of your spouse's" : ""}.</p>
        </>
      ) : null}
    </Panel>
  );
}

/** Each kind of earning, tax and deduction, so far and as the year is heading. */
function YearInDetail({ ytd, year, open, className }: { ytd: YtdSummary; year: number; /** Whether paychecks are still to come. */ open: boolean; className?: string }) {
  const end = ytd.annualExtrapolation;
  const groups: { title: string; now: YtdBreakdownLine[]; end: YtdBreakdownLine[] }[] = [
    { title: "Earnings", now: ytd.earnings, end: end.earnings },
    { title: "Taxes", now: ytd.taxes, end: end.taxes },
    { title: "Pre-tax deductions", now: ytd.preTaxDeductions, end: end.preTaxDeductions },
    { title: "Post-tax deductions", now: ytd.postTaxDeductions, end: end.postTaxDeductions },
    { title: "Paid by your employer", now: ytd.employerContributions, end: end.employerContributions },
  ].filter((g) => g.now.length > 0);
  if (groups.length === 0) return null;
  const sum = (lines: YtdBreakdownLine[]) => lines.reduce((s, l) => s + l.amount, 0);
  const share = (n: number) => (ytd.grossPay > 0 ? `${((n / ytd.grossPay) * 100).toFixed(1)}%` : "");
  return (
    <Panel title={`${year} in detail`} note={open ? "The year-end figures add the paychecks still to come at your latest pay." : undefined} className={className}>
      <DataTable label={`${year} in detail`} columns={[{ label: "" }, { label: "So far", num: true }, { label: "Of gross", num: true, wide: true }, ...(open ? [{ label: "By year end", num: true }] : [])]}>
        {groups.map((g) => [
          <tr key={g.title} className="font-semibold">
            <td>{g.title}</td>
            <td className="num">{formatUsd(sum(g.now))}</td>
            <td className="num max-sm:hidden">{g.title === "Earnings" ? "" : share(sum(g.now))}</td>
            {open ? <td className="num">{formatUsd(sum(g.end))}</td> : null}
          </tr>,
          // A stub with no lines of its own only repeats the total.
          ...(g.now.length === 1 && /^(earnings|taxes|(pre|post)-tax deductions)$/i.test(g.now[0]!.label) ? [] : g.now).map((l) => {
            const later = g.end.find((x) => x.label === l.label);
            return (
              <tr key={`${g.title}-${l.label}`} className="text-sm">
                <td style={{ paddingLeft: "1.5rem" }}>{l.label}{l.hours ? <span className="text-muted">, {l.hours.toLocaleString("en-US", { maximumFractionDigits: 1 })} h</span> : null}</td>
                <td className="num">{formatUsd(l.amount)}</td>
                <td className="num max-sm:hidden">{share(l.amount)}</td>
                {open ? <td className="num">{later ? formatUsd(later.amount) : ""}</td> : null}
              </tr>
            );
          }),
        ])}
      </DataTable>
    </Panel>
  );
}
