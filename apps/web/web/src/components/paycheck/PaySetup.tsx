import { useEffect, useRef, useState } from "react";
import clsx from "clsx";
import { GOES_TO_LABELS, placeOf } from "../../lib/deposits";
import { formatUsd } from "../../lib/format";
import {
  PAY_FREQUENCY_LABELS,
  PAY_TYPE_LABELS,
  PRE_TAX_DEDUCTION_CATEGORIES,
  deductionCategory,
  effectiveRateAt,
  formatIsoDate,
  formatPercent,
  inferPayRatesFromLogs,
  isTaxSetupIncomplete,
  parseIsoDate,
  type DeductionCategory,
  type DirectDeposit,
  type PayFrequency,
  type PayRateChange,
  type PayType,
  type TaxOverrides,
} from "../../lib/salary";
import { useSalaryData } from "../../lib/salaryData";
import { FILING_STATUS_LABELS } from "../../lib/tax";
import { usePlaces } from "../../lib/useAccounts";
import { SegmentedControl } from "../ui";
import { DirectDepositSheet } from "./DirectDepositSheet";
import { TaxSetupSheet } from "./TaxSetupSheet";

/** What a paycheck is worked out from. Changes save as they are made. */
export function PaySetup({ year }: { year: number }) {
  const { config, calculation: calc, setConfig } = useSalaryData();
  const [taxOpen, setTaxOpen] = useState(false);
  const logged = (config.paycheckLog ?? []).length > 0;
  const rate = effectiveRateAt(config, Date.now());
  const weekly = config.payFrequency === "WEEKLY" || config.payFrequency === "BIWEEKLY";

  return (
    <div className="grid gap-5 lg:grid-cols-2 items-start">
      <div className="space-y-5">
        <section className="card p-5 space-y-4">
          <h2 className="font-semibold">Pay and schedule</h2>
          <SegmentedControl ariaLabel="How you're paid" value={config.payType} onChange={(payType) => setConfig((c) => ({ ...c, payType }))} options={(Object.keys(PAY_TYPE_LABELS) as PayType[]).map((id) => ({ id, label: PAY_TYPE_LABELS[id] }))} />
          {logged ? (
            <p className="text-sm text-muted">
              Your rate, {config.payType === "SALARY" ? `${formatUsd(rate.annualSalary)} a year` : `${formatUsd(rate.hourlyRate)} an hour`}, comes from the paychecks you logged and the raises below.
            </p>
          ) : config.payType === "SALARY" ? (
            <NumberField label="Annual salary" value={config.annualSalary ?? 0} onChange={(v) => setConfig((c) => ({ ...c, annualSalary: v }))} money />
          ) : (
            <NumberField label="Hourly rate" value={config.hourlyRate} onChange={(v) => setConfig((c) => ({ ...c, hourlyRate: v }))} money />
          )}
          <div className="grid grid-cols-1 sm:grid-cols-3 gap-3">
            {config.payType === "SALARY" ? null : <NumberField label="Hours a paycheck" value={config.standardHoursPerPeriod} onChange={(v) => setConfig((c) => ({ ...c, standardHoursPerPeriod: v }))} />}
            <NumberField label="Usual overtime hours" value={config.overtimeHours} onChange={(v) => setConfig((c) => ({ ...c, overtimeHours: v }))} />
            <NumberField label="Overtime multiplier" value={config.overtimeMultiplier} onChange={(v) => setConfig((c) => ({ ...c, overtimeMultiplier: v }))} />
          </div>
          <div className="grid grid-cols-1 sm:grid-cols-2 gap-3">
            <div>
              <label className="label" htmlFor="pay-frequency">Paid</label>
              <select id="pay-frequency" className="input" value={config.payFrequency} onChange={(e) => setConfig((c) => ({ ...c, payFrequency: e.target.value as PayFrequency }))}>
                {(Object.keys(PAY_FREQUENCY_LABELS) as PayFrequency[]).map((f) => <option key={f} value={f}>{PAY_FREQUENCY_LABELS[f]}</option>)}
              </select>
            </div>
            <div>
              <label className="label" htmlFor="first-payday">First payday of the year</label>
              <input id="first-payday" className="input" type="date" value={config.firstPaydayOfYearMillis ? formatIsoDate(config.firstPaydayOfYearMillis) : ""} onChange={(e) => setConfig((c) => ({ ...c, firstPaydayOfYearMillis: parseIsoDate(e.target.value) }))} />
            </div>
          </div>
          <p className="text-xs text-muted">{weekly ? "Paydays are counted from the first one, or from paychecks you logged." : "The first payday makes monthly figures more exact."}</p>
        </section>

        <PayRateHistorySection payType={config.payType} history={config.payRateHistory ?? []} onChange={(list) => setConfig((c) => ({ ...c, payRateHistory: list }))} inferred={inferPayRatesFromLogs(config, year)} year={year} />
        <DirectDepositsSection deposits={config.directDeposits} allocations={calc.depositAllocations} netPay={calc.netPay} onChange={(list) => setConfig((c) => ({ ...c, directDeposits: list }))} />
      </div>

      <div className="space-y-5">
        <section className="card p-5 space-y-3">
          <div className="flex items-center justify-between gap-3">
            <h2 className="font-semibold">Taxes</h2>
            <button type="button" className={clsx(isTaxSetupIncomplete(config) ? "btn-primary" : "btn-ghost", "text-sm")} onClick={() => setTaxOpen(true)}>Filing status and state</button>
          </div>
          <p className="text-sm text-muted">
            {isTaxSetupIncomplete(config) ? "Choose your state so withholding can be worked out." : `${FILING_STATUS_LABELS[config.filingStatus]}, ${config.state}.`} To match your paystub, type its rate over any of these. Leave a rate blank to use the estimate.
          </p>
          <EditableTaxLine
            label="Federal income tax"
            amount={calc.federalTax}
            defaultRate={calc.federalEffectiveRate}
            customRate={config.taxOverrides.customFederalTaxRate}
            exempt={config.taxOverrides.isExemptFromFederal}
            onExemptChange={(v) => updateTaxOverrides(setConfig, { isExemptFromFederal: v })}
            onRateChange={(v) =>
              updateTaxOverrides(setConfig, { customFederalTaxRate: v })
            }
          />
          <EditableTaxLine
            label="State income tax"
            amount={calc.stateTax}
            defaultRate={calc.stateTaxRate}
            customRate={config.taxOverrides.customStateTaxRate}
            exempt={config.taxOverrides.isExemptFromState}
            onExemptChange={(v) => updateTaxOverrides(setConfig, { isExemptFromState: v })}
            onRateChange={(v) =>
              updateTaxOverrides(setConfig, { customStateTaxRate: v })
            }
          />
          <EditableTaxLine
            label={config.county.trim() ? `${config.county} tax` : "County/local tax"}
            amount={calc.countyTax}
            defaultRate={calc.countyTaxRate}
            customRate={config.taxOverrides.customCountyTaxRate}
            exempt={config.taxOverrides.isExemptFromLocal}
            onExemptChange={(v) => updateTaxOverrides(setConfig, { isExemptFromLocal: v })}
            onRateChange={(v) =>
              updateTaxOverrides(setConfig, { customCountyTaxRate: v })
            }
          />
          <EditableTaxLine
            label="Social Security"
            amount={calc.socialSecurity}
            defaultRate={calc.socialSecurityRate}
            customRate={config.taxOverrides.customSocialSecurityRate}
            onRateChange={(v) =>
              updateTaxOverrides(setConfig, { customSocialSecurityRate: v })
            }
          />
          <EditableTaxLine
            label="Medicare"
            amount={calc.medicare}
            defaultRate={calc.medicareRate}
            customRate={config.taxOverrides.customMedicareRate}
            onRateChange={(v) =>
              updateTaxOverrides(setConfig, { customMedicareRate: v })
            }
          />
          <div className="flex justify-between border-t border-outline pt-2 text-sm font-semibold">
            <span>Total, {formatPercent(calc.effectiveTaxRate)} of gross</span>
            <span className="font-mono tabular-nums">{formatUsd(calc.totalTaxes)}</span>
          </div>
        </section>
        <DeductionsSection title="Pre-Tax Deductions" deductions={config.preTaxDeductions} onChange={(list) => setConfig((c) => ({ ...c, preTaxDeductions: list }))} isPreTax />
        <DeductionsSection title="Post-Tax Deductions" deductions={config.postTaxDeductions} onChange={(list) => setConfig((c) => ({ ...c, postTaxDeductions: list }))} isPreTax={false} />
      </div>

      <TaxSetupSheet open={taxOpen} onClose={() => setTaxOpen(false)} config={config} setConfig={setConfig} />
    </div>
  );
}

function PayRateHistorySection({
  payType,
  history,
  onChange,
  inferred,
  year,
}: {
  payType: PayType;
  history: PayRateChange[];
  onChange: (list: PayRateChange[]) => void;
  inferred?: ReturnType<typeof inferPayRatesFromLogs>;
  year?: number;
}) {
  const sorted = [...history]
    .filter((h) =>
      year == null
        ? true
        : new Date(h.effectiveDate).getFullYear() === year ||
          !h.id.startsWith("inferred-"),
    )
    .sort((a, b) => b.effectiveDate - a.effectiveDate);
  const inferredById = new Map(
    (inferred?.raises ?? []).map((r) => [r.id, r]),
  );
  const add = () => {
    onChange([
      ...history,
      {
        id: crypto.randomUUID(),
        effectiveDate: Date.now(),
        payType,
        hourlyRate: payType === "HOURLY" ? 0 : undefined,
        annualSalary: payType === "SALARY" ? 0 : undefined,
        note: "",
      },
    ]);
  };
  const update = (id: string, patch: Partial<PayRateChange>) =>
    onChange(history.map((h) => (h.id === id ? { ...h, ...patch } : h)));

  return (
    <section className="card p-5 space-y-3">
      <div className="flex items-center justify-between gap-2">
        <h2 className="font-semibold">Pay Rate History (Raises)</h2>
        <button type="button" className="btn-ghost text-sm py-1" onClick={add}>
          Add
        </button>
      </div>
      <p className="text-sm text-muted">
        Auto-filled from logged paychecks when regular pay increases. Starting
        pay comes from your first paycheck of the year; later bumps become
        raises with percent and per-paycheck change.
      </p>
      {inferred?.startingRate ? (
        <div className="card-quiet p-3 text-sm space-y-1">
          <p className="text-body font-medium">Starting pay ({year})</p>
          <p className="text-muted">
            From first paycheck on {formatIsoDate(inferred.startingRate.effectiveDate)}
            :{" "}
            <span className="money text-body">
              {formatUsd(inferred.startingRate.regularGrossPerPaycheck)}
            </span>{" "}
            per paycheck
            {inferred.startingRate.payType === "SALARY" ? (
              <>
                {" "}
                ·{" "}
                <span className="money text-body">
                  {formatUsd(inferred.startingRate.annualSalary ?? 0)}
                </span>{" "}
                annual
              </>
            ) : (
              <>
                {" "}
                ·{" "}
                <span className="money text-body">
                  {formatUsd(inferred.startingRate.hourlyRate)}
                </span>
                /hr
              </>
            )}
          </p>
        </div>
      ) : null}
      {sorted.length === 0 ? null : (
        <ul className="space-y-3">
          {sorted.map((h) => {
            const inferredRaise = inferredById.get(h.id);
            return (
            <li key={h.id} className="space-y-2 pb-3 divider-line last:border-0">
              {inferredRaise ? (
                <p className="text-xs text-success font-medium">
                  +{inferredRaise.percentIncrease.toFixed(1)}% raise · +
                  {formatUsd(inferredRaise.perPaycheckIncrease)} per paycheck
                </p>
              ) : null}
              <div className="grid grid-cols-2 gap-2">
                <div>
                  <label className="label">Effective date</label>
                  <input
                    className="input"
                    type="date"
                    value={
                      h.effectiveDate ? formatIsoDate(h.effectiveDate) : ""
                    }
                    onChange={(e) =>
                      update(h.id, {
                        effectiveDate:
                          parseIsoDate(e.target.value) ?? h.effectiveDate,
                      })
                    }
                  />
                </div>
                <NumberField
                  label={h.payType === "SALARY" ? "Annual salary" : "Hourly rate"}
                  value={
                    h.payType === "SALARY"
                      ? (h.annualSalary ?? 0)
                      : (h.hourlyRate ?? 0)
                  }
                  onChange={(v) =>
                    update(
                      h.id,
                      h.payType === "SALARY"
                        ? { annualSalary: v }
                        : { hourlyRate: v },
                    )
                  }
                  money
                />
              </div>
              <input
                className="input text-sm"
                value={h.note ?? ""}
                onChange={(e) => update(h.id, { note: e.target.value })}
                placeholder="Note (e.g. annual merit raise)"
              />
              <button
                type="button"
                className="btn-ghost text-xs text-error py-1"
                onClick={() => onChange(history.filter((x) => x.id !== h.id))}
              >
                Remove
              </button>
            </li>
            );
          })}
        </ul>
      )}
    </section>
  );
}

function updateTaxOverrides(
  setConfig: ReturnType<typeof useSalaryData>["setConfig"],
  patch: Partial<TaxOverrides>,
) {
  setConfig((c) => ({
    ...c,
    taxOverrides: { ...c.taxOverrides, ...patch },
  }));
}

function EditableTaxLine({
  label,
  amount,
  defaultRate,
  customRate,
  exempt,
  onExemptChange,
  onRateChange,
}: {
  label: string;
  amount: number;
  defaultRate: number;
  customRate?: number | null;
  exempt?: boolean;
  onExemptChange?: (exempt: boolean) => void;
  onRateChange: (rate: number | null) => void;
}) {
  return (
    <div className="flex items-center justify-between gap-2 text-sm py-1">
      <div className="min-w-0">
        <span className="text-muted">{label}</span>
        {onExemptChange ? (
          <label className="flex items-center gap-1.5 text-xs text-muted mt-0.5 cursor-pointer">
            <input
              type="checkbox"
              checked={Boolean(exempt)}
              onChange={(e) => onExemptChange(e.target.checked)}
            />
            Exempt
          </label>
        ) : null}
      </div>
      <div className="flex items-center gap-2 shrink-0">
        <span className="money">{formatUsd(amount)}</span>
        <PercentRateInput
          className="input w-20 text-xs py-1"
          defaultRate={defaultRate}
          value={customRate}
          disabled={exempt}
          onChange={onRateChange}
          aria-label={`${label} override rate`}
        />
      </div>
    </div>
  );
}

function depositSplitLabel(d: DirectDeposit): string {
  if (d.isRemainder) return "Remainder";
  if (d.isPercentage) return `${d.amount}% of net`;
  return formatUsd(d.amount);
}

function DirectDepositsSection({
  deposits,
  allocations,
  netPay,
  onChange,
  hint,
  onReset,
}: {
  deposits: DirectDeposit[];
  allocations: ReturnType<typeof useSalaryData>["calculation"]["depositAllocations"];
  netPay: number;
  onChange: (list: DirectDeposit[]) => void;
  hint?: string;
  onReset?: () => void;
}) {
  const [sheetOpen, setSheetOpen] = useState(false);
  const [editingDeposit, setEditingDeposit] = useState<DirectDeposit | null>(
    null,
  );

  const places = usePlaces();
  const allocationById = new Map(
    allocations.map((a) => [a.deposit.id, a.calculatedAmount]),
  );
  const allocatedSum = allocations.reduce((s, a) => s + a.calculatedAmount, 0);
  const unallocated = netPay - allocatedSum;

  const openAdd = () => {
    setEditingDeposit(null);
    setSheetOpen(true);
  };

  const openEdit = (deposit: DirectDeposit) => {
    setEditingDeposit(deposit);
    setSheetOpen(true);
  };

  const closeSheet = () => {
    setSheetOpen(false);
    setEditingDeposit(null);
  };

  const saveDeposit = (draft: DirectDeposit) => {
    const exists = deposits.some((d) => d.id === draft.id);
    let next = exists
      ? deposits.map((d) => (d.id === draft.id ? draft : d))
      : [...deposits, { ...draft, sortOrder: deposits.length }];

    if (draft.isRemainder) {
      next = next.map((d) => ({
        ...d,
        isRemainder: d.id === draft.id,
      }));
    }

    onChange(next);
    closeSheet();
  };

  const removeDeposit = (id: string) => {
    onChange(deposits.filter((d) => d.id !== id));
  };

  const sorted = [...deposits].sort((a, b) => a.sortOrder - b.sortOrder);

  return (
    <section className="card p-5 space-y-3">
      <div className="flex items-center justify-between gap-2">
        <h2 className="font-semibold">Direct Deposits</h2>
        <div className="flex items-center gap-2 shrink-0">
          {onReset ? (
            <button
              type="button"
              className="btn-ghost text-xs py-1"
              onClick={onReset}
            >
              Reset to Summary
            </button>
          ) : null}
          <button type="button" className="btn-ghost text-sm py-1" onClick={openAdd}>
            Add
          </button>
        </div>
      </div>
      {hint ? <p className="text-xs text-muted">{hint}</p> : null}
      {sorted.length === 0 ? (
        <p className="text-sm text-muted">
          Say which accounts your pay goes to, such as checking, bitcoin or a
          brokerage. Each paycheck you log starts with it.
        </p>
      ) : (
        <ul className="space-y-2">
          {sorted.map((d) => {
            const amount = allocationById.get(d.id);
            return (
              <li
                key={d.id}
                className="flex items-center justify-between gap-3 py-2 divider-line last:border-0"
              >
                <div className="min-w-0 flex-1">
                  <p className="text-body font-medium truncate">
                    {placeOf(d, places).name}
                  </p>
                  <p className="text-xs text-muted truncate">
                    {[GOES_TO_LABELS[placeOf(d, places).goesTo], d.bankName, depositSplitLabel(d)]
                      .filter(Boolean)
                      .join(" · ")}
                  </p>
                </div>
                <div className="flex items-center gap-2 shrink-0">
                  {amount != null ? (
                    <span className="money text-base">{formatUsd(amount)}</span>
                  ) : null}
                  <button
                    type="button"
                    className="btn-ghost text-xs py-1 px-2"
                    onClick={() => openEdit(d)}
                  >
                    Edit
                  </button>
                  <button
                    type="button"
                    className="btn-ghost text-xs py-1 px-2 text-error"
                    onClick={() => removeDeposit(d.id)}
                  >
                    Del
                  </button>
                </div>
              </li>
            );
          })}
          {unallocated > 0.01 ? (
            <li className="flex items-center justify-between gap-3 py-2 border-t border-outline">
              <p className="text-sm font-medium text-warn">Unallocated</p>
              <span className="money text-warn">{formatUsd(unallocated)}</span>
            </li>
          ) : null}
        </ul>
      )}

      <DirectDepositSheet
        open={sheetOpen}
        deposit={editingDeposit}
        depositCount={deposits.length}
        onClose={closeSheet}
        onSave={saveDeposit}
      />
    </section>
  );
}

function decimalDisplayValue(n: number): string {
  return n === 0 ? "" : String(n);
}

function percentDisplayValue(rate: number | null | undefined): string {
  if (rate == null) return "";
  const pct = rate * 100;
  return pct === 0 ? "" : String(pct);
}

function PercentRateInput({
  value,
  onChange,
  defaultRate,
  disabled,
  className,
  "aria-label": ariaLabel,
}: {
  value: number | null | undefined;
  onChange: (rate: number | null) => void;
  defaultRate: number;
  disabled?: boolean;
  className?: string;
  "aria-label"?: string;
}) {
  const [text, setText] = useState(() => percentDisplayValue(value));

  useEffect(() => {
    setText((prev) => {
      const parsed = Number.parseFloat(prev);
      if (
        prev !== "" &&
        prev !== "." &&
        Number.isFinite(parsed) &&
        value != null &&
        Math.abs(parsed / 100 - value) < 1e-9
      ) {
        return prev;
      }
      if (prev === "" && (value == null || value === 0)) return prev;
      return percentDisplayValue(value);
    });
  }, [value]);

  return (
    <input
      className={className}
      inputMode="decimal"
      placeholder={`${(defaultRate * 100).toFixed(1)}%`}
      value={text}
      disabled={disabled}
      aria-label={ariaLabel}
      onChange={(e) => {
        const raw = e.target.value;
        if (raw !== "" && !/^\d*\.?\d*$/.test(raw)) return;
        setText(raw);
        if (raw === "" || raw === ".") {
          onChange(null);
          return;
        }
        const n = Number.parseFloat(raw);
        if (Number.isFinite(n)) onChange(n / 100);
      }}
      onBlur={() => {
        if (text === "" || text === ".") {
          setText("");
          onChange(null);
          return;
        }
        const n = Number.parseFloat(text);
        if (Number.isFinite(n)) {
          onChange(n / 100);
          setText(String(n));
        } else {
          setText("");
          onChange(null);
        }
      }}
    />
  );
}

function DecimalInput({
  value,
  onChange,
  className,
  placeholder,
}: {
  value: number;
  onChange: (n: number) => void;
  className?: string;
  placeholder?: string;
}) {
  const [text, setText] = useState(() => decimalDisplayValue(value));

  useEffect(() => {
    setText((prev) => {
      const parsed = Number.parseFloat(prev);
      if (prev !== "" && prev !== "." && Number.isFinite(parsed) && parsed === value) {
        return prev;
      }
      return decimalDisplayValue(value);
    });
  }, [value]);

  return (
    <input
      className={className}
      inputMode="decimal"
      placeholder={placeholder}
      value={text}
      onChange={(e) => {
        const raw = e.target.value;
        if (raw !== "" && !/^\d*\.?\d*$/.test(raw)) return;
        setText(raw);
        if (raw === "" || raw === ".") {
          onChange(0);
          return;
        }
        const n = Number.parseFloat(raw);
        if (Number.isFinite(n)) onChange(n);
      }}
      onBlur={() => {
        const n = Number.parseFloat(text);
        setText(Number.isFinite(n) ? String(n) : "");
        if (Number.isFinite(n)) onChange(n);
        else onChange(0);
      }}
    />
  );
}

function NumberField({
  label,
  value,
  onChange,
  money = false,
}: {
  label: string;
  value: number;
  onChange: (v: number) => void;
  money?: boolean;
}) {
  return (
    <div>
      <label className="label">{label}</label>
      <DecimalInput
        className={clsx("input", money && "money")}
        value={value}
        onChange={onChange}
      />
    </div>
  );
}

function DeductionRow({
  deduction,
  isPreTax,
  autoFocusName,
  onNameFocused,
  onChange,
  onRemove,
}: {
  deduction: ReturnType<
    typeof useSalaryData
  >["config"]["preTaxDeductions"][number];
  isPreTax: boolean;
  autoFocusName: boolean;
  onNameFocused: () => void;
  onChange: (next: ReturnType<
    typeof useSalaryData
  >["config"]["preTaxDeductions"][number]) => void;
  onRemove: () => void;
}) {
  const nameRef = useRef<HTMLInputElement>(null);

  useEffect(() => {
    if (!autoFocusName) return;
    nameRef.current?.focus();
    onNameFocused();
  }, [autoFocusName, onNameFocused]);

  return (
    <li className="space-y-2 pb-3 divider-line last:border-0">
      <input
        ref={nameRef}
        className="input"
        value={deduction.name}
        onChange={(e) => onChange({ ...deduction, name: e.target.value })}
        placeholder={isPreTax ? "e.g. 401(k)" : "e.g. Union dues"}
      />
      {isPreTax ? (
        <label className="block space-y-1">
          <span className="text-xs text-muted">
            Type (health, HSA, FSA and transit also skip Social Security and
            Medicare; a traditional 401(k) doesn't)
          </span>
          <select
            className="input"
            value={
              PRE_TAX_DEDUCTION_CATEGORIES.some(
                (c) => c.id === deductionCategory(deduction),
              )
                ? deductionCategory(deduction)
                : "OTHER"
            }
            onChange={(e) =>
              onChange({
                ...deduction,
                category: e.target.value as DeductionCategory,
              })
            }
          >
            {PRE_TAX_DEDUCTION_CATEGORIES.map((c) => (
              <option key={c.id} value={c.id}>
                {c.label}
              </option>
            ))}
          </select>
        </label>
      ) : null}
      <div className="grid grid-cols-2 gap-2">
        <DecimalInput
          className="input money"
          value={deduction.amount}
          placeholder="0.00"
          onChange={(amount) => onChange({ ...deduction, amount })}
        />
        <label className="flex items-center gap-2 text-sm text-muted px-1">
          <input
            type="checkbox"
            checked={deduction.isPercentage}
            onChange={(e) =>
              onChange({ ...deduction, isPercentage: e.target.checked })
            }
          />
          % of gross
        </label>
      </div>
      <button
        type="button"
        className="btn-ghost text-xs text-error py-1"
        onClick={onRemove}
      >
        Remove
      </button>
    </li>
  );
}

function DeductionsSection({
  title,
  deductions,
  onChange,
  isPreTax,
}: {
  title: string;
  deductions: ReturnType<typeof useSalaryData>["config"]["preTaxDeductions"];
  onChange: (
    list: ReturnType<typeof useSalaryData>["config"]["preTaxDeductions"],
  ) => void;
  isPreTax: boolean;
}) {
  const [focusNameId, setFocusNameId] = useState<string | null>(null);

  const add = () => {
    const id = crypto.randomUUID();
    setFocusNameId(id);
    onChange([
      ...deductions,
      {
        id,
        name: "",
        amount: 0,
        isPercentage: false,
        isEnabled: true,
        type: isPreTax ? "PRE_TAX" : "POST_TAX",
      },
    ]);
  };

  return (
    <section className="card p-5 space-y-3">
      <div className="flex items-center justify-between gap-2">
        <h2 className="font-semibold">{title}</h2>
        <button type="button" className="btn-ghost text-sm py-1" onClick={add}>
          Add
        </button>
      </div>
      {deductions.length === 0 ? (
        <p className="text-sm text-muted">None configured.</p>
      ) : (
        <ul className="space-y-3">
          {deductions.map((d) => (
            <DeductionRow
              key={d.id}
              deduction={d}
              isPreTax={isPreTax}
              autoFocusName={d.id === focusNameId}
              onNameFocused={() => setFocusNameId(null)}
              onChange={(next) =>
                onChange(deductions.map((x) => (x.id === d.id ? next : x)))
              }
              onRemove={() => onChange(deductions.filter((x) => x.id !== d.id))}
            />
          ))}
        </ul>
      )}
    </section>
  );
}
