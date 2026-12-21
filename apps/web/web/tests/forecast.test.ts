import { describe, expect, it } from "vitest";
import { upcomingDueDates, type Bill } from "../src/lib/bill";
import { axisUsd, niceTicks } from "../src/components/charts/LineChart";
import { defaultCreditAccount } from "../src/lib/creditAccount";
import { buildForecast, netToChecking } from "../src/lib/forecast";
import { changeOver, parseHistory } from "../src/lib/netWorthHistory";
import { calculatePaycheck, defaultSalaryConfig, type SalaryConfig } from "../src/lib/salary";

const day = (m: number, d: number, y = 2026) => new Date(y, m - 1, d).getTime();
const NOW = day(12, 21) + 10 * 3_600_000;
const bill = (over: Partial<Bill>): Bill => ({ id: "b", name: "Phone", amount: 90, subcategory: "PHONE", frequency: "MONTHLY", dueDay: 5, isRecurring: true, createdAt: day(12, 20), ...over });
const checking = { id: "c", name: "Checking", type: "CHECKING" as const, balance: 1000 };
const run = (over: Partial<Parameters<typeof buildForecast>[0]>) => buildForecast({ bankAccounts: [checking], bills: [], creditAccounts: [], pays: [], now: NOW, ...over })!;
const dates = (f: { events: { date: number }[] }) => f.events.map((e) => e.date);

describe("dates still to pay", () => {
  const upTo = day(3, 1, 2027);
  it.each([
    ["later this month", { dueDay: 28 }, [day(12, 28), day(1, 28, 2027), day(2, 28, 2027)]],
    ["today", { dueDay: 21 }, [day(12, 21), day(1, 21, 2027), day(2, 21, 2027)]],
    ["the 31st in short months", { dueDay: 31 }, [day(12, 31), day(1, 31, 2027), day(2, 28, 2027)]],
    ["paid early", { dueDay: 28, isPaid: true, lastPaidDate: day(12, 20) }, [day(1, 28, 2027), day(2, 28, 2027)]],
    ["last month's paid", { dueDay: 28, isPaid: true, lastPaidDate: day(11, 28) }, [day(12, 28), day(1, 28, 2027), day(2, 28, 2027)]],
    ["a card, due today", { dueDay: 21, linkedCreditAccountId: "x" }, [day(12, 21), day(1, 21, 2027), day(2, 21, 2027)]],
    ["a card, paid", { dueDay: 21, linkedCreditAccountId: "x", paymentHistory: [{ date: day(12, 19), amount: 90 }] }, [day(1, 21, 2027), day(2, 21, 2027)]],
    ["one time, to come", { isRecurring: false, renewalDateMillis: day(1, 2, 2027) }, [day(1, 2, 2027)]],
    ["one time, paid", { isRecurring: false, renewalDateMillis: day(1, 2, 2027), isPaid: true }, []],
    ["cancelled", { isCancelled: true }, []],
  ] as [string, Partial<Bill>, number[]][])("%s", (_, over, want) => {
    expect(upcomingDueDates(bill(over), upTo, NOW)).toEqual(want);
  });
});

describe("the checking forecast", () => {
  it("needs a checking balance", () => {
    expect(buildForecast({ bankAccounts: [{ ...checking, type: "SAVINGS" }], bills: [], creditAccounts: [], pays: [], now: NOW })).toBeNull();
  });

  it("takes bills off on their dates and finds the lowest day", () => {
    const f = run({ bills: [bill({ dueDay: 28 }), bill({ id: "r", name: "Rent", amount: 950, dueDay: 1 })] });
    expect(f.days[0]).toEqual({ date: day(12, 21), balance: 1000 });
    expect(f.days).toHaveLength(43);
    expect(f.days.find((d) => d.date === day(1, 1, 2027))!.balance).toBe(-40);
    expect(f.low).toEqual({ date: day(2, 1, 2027), balance: 1000 - 90 * 2 - 950 * 2 });
  });

  it("leaves out what a card, savings or someone else pays", () => {
    const f = run({
      bills: [
        bill({ id: "1", payFromCreditAccountId: "card" }),
        bill({ id: "2", payFromBankAccountId: "savings" }),
        bill({ id: "3", coverage: "full" }),
        bill({ id: "4", payFromBankAccountId: "c", coverage: "partial", coveredAmount: 30 }),
      ],
    });
    expect(f.events.map((e) => e.amount)).toEqual([-60]);
  });

  it("counts an overdue bill today, unless autopay has likely paid it", () => {
    const late = { createdAt: day(1, 1), dueDay: 15, renewalDateMillis: day(12, 15) };
    expect(run({ bills: [bill(late)] }).events[0]).toMatchObject({ date: day(12, 21), overdue: true });
    expect(dates(run({ bills: [bill({ ...late, autoPay: true })] }))).toEqual([day(1, 15, 2027)]);
  });

  it("counts a card once, through its bill or by itself, and a full payoff only once", () => {
    const card = { ...defaultCreditAccount(), id: "card", name: "Card", type: "CREDIT_CARD" as const, currentBalance: 500, dueDay: 24, minimumPaymentType: "FULL_BALANCE" as const };
    expect(run({ creditAccounts: [card] }).events.map((e) => [e.date, e.amount])).toEqual([[day(12, 24), -500]]);
    const linked = bill({ name: "Card", dueDay: 24, linkedCreditAccountId: "card" });
    expect(run({ creditAccounts: [card], bills: [linked] }).events.map((e) => [e.date, e.amount])).toEqual([[day(12, 24), -500]]);
    const loan = { ...card, type: "CAR_LOAN" as const, minimumPaymentType: "FIXED" as const, minimumPaymentValue: 200, monthlyPaymentAmount: 200 };
    expect(dates(run({ creditAccounts: [loan] }))).toEqual([day(12, 24), day(1, 24, 2027)]);
  });

  it("adds paydays, less what goes to savings", () => {
    const pay: SalaryConfig = { ...defaultSalaryConfig(), hourlyRate: 40, payFrequency: "BIWEEKLY", firstPaydayOfYearMillis: day(1, 2) };
    const net = calculatePaycheck(pay).netPay;
    const f = run({ pays: [{ pay }] });
    expect(dates(f)).toEqual([day(1, 1, 2027), day(1, 15, 2027), day(1, 29, 2027)]);
    expect(f.events[0]!.amount).toBeCloseTo(net, 6);
    const deposit = { id: "s", bankName: "", amount: 250, isPercentage: false, isRemainder: false, sortOrder: 0 };
    expect(netToChecking({ ...pay, directDeposits: [{ ...deposit, accountName: "Emergency savings" }] })).toBeCloseTo(net - 250, 6);
    expect(netToChecking({ ...pay, directDeposits: [{ ...deposit, accountName: "Checking" }] }, [checking])).toBeCloseTo(net, 6);
  });
});

it("a balance's change is over 30 days, or since it was first saved", () => {
  const line = Array.from({ length: 40 }, (_, i) => i);
  expect(changeOver(line)).toEqual({ amount: 30, days: 30 });
  expect(changeOver([null, null, 5, 9])).toEqual({ amount: 4, days: 1 });
  expect(changeOver([7])).toBeNull();
  expect(changeOver([null, null])).toBeNull();
});

it("history days are local dates", () => {
  const h = parseHistory({ days: [{ date: "2026-12-21", total: "-5.50", assets: "1", debt: "6.5" }], accounts: [{ id: "a", values: [null] }] });
  expect(h.days[0]).toEqual({ date: day(12, 21), total: -5.5, assets: 1, debt: 6.5 });
  expect(h.accounts.get("a")).toEqual([null]);
});

it("axes use round steps that cover the data", () => {
  expect(niceTicks(0, 5400)).toEqual([0, 2000, 4000, 6000]);
  expect(niceTicks(-300, 900)).toEqual([-500, 0, 500, 1000]);
  expect(niceTicks(5, 5).length).toBeGreaterThan(1);
  expect([axisUsd(2000), axisUsd(152_500, 2500), axisUsd(-20_000, 10_000), axisUsd(1_200_000, 100_000)]).toEqual(["$2,000", "$152.5K", "-$20K", "$1.2M"]);
});
