import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { currentPeriodMonth, defaultBudgetConfig, computeBudgetSummary, savingsAmount } from "../src/lib/budget";
import { depositTotals, fillDeposits, matchUsual, placeOf, placesFrom, savedFromPay, takeRest, unassigned, usualDeposits, type Place } from "../src/lib/deposits";
import { netToChecking } from "../src/lib/forecast";
import { calculatePaycheck, defaultSalaryConfig, parseSalaryRecord, type DirectDeposit, type PaycheckLogEntry, type SalaryConfig } from "../src/lib/salary";
import { Records } from "../src/lib/server/records";
import { depositsFrom, openSplit } from "../src/components/paycheck/DepositSplit";
import { startServer, type TestServer } from "./server";

// Android's DepositsTest has the same cases.
const day = (y: number, m: number, d: number) => new Date(y, m - 1, d).getTime();
const dep = (id: string, accountName: string, over: Partial<DirectDeposit> = {}): DirectDeposit => ({ id, accountName, bankName: "", amount: 0, isPercentage: false, isRemainder: false, sortOrder: 0, ...over });
const river = dep("r", "River", { goesTo: "BITCOIN", amount: 500 });
const brokerage = dep("b", "Brokerage", { goesTo: "INVESTMENT", amount: 10, isPercentage: true, sortOrder: 1 });
const rest = dep("c", "Checking", { goesTo: "CHECKING", isRemainder: true, sortOrder: 2 });
const SPLIT = [river, brokerage, rest];
const amounts = (l: { accountName: string; amount: number }[]) => l.map((d) => [d.accountName, d.amount]);
const log = (id: string, payDate: number, netPay: number, deposits?: PaycheckLogEntry["deposits"]): PaycheckLogEntry => ({ id, payDate, grossPay: netPay, netPay, deposits });
const PLACES: Place[] = placesFrom([{ id: "chk", name: "Checking" }, { id: "ira", name: "Old IRA", type: "RETIREMENT" }], [{ id: "w", name: "Stack", sats: 1 } as never]);

describe("where a deposit goes", () => {
  it.each([
    ["the account it names, whatever it is called now", { accountName: "Cold", accountId: "w" }, ["Stack", "BITCOIN"]],
    ["an account of the same name", { accountName: " checking " }, ["Checking", "CHECKING"]],
    ["what was chosen", { accountName: "River", goesTo: "OTHER" as const }, ["River", "OTHER"]],
    ["an account that is gone, by what was chosen", { accountName: "Cold", accountId: "gone", goesTo: "BITCOIN" as const }, ["Cold", "BITCOIN"]],
    ["River, from before it was asked", { accountName: "River", accountType: "CHECKING" }, ["River", "BITCOIN"]],
    ["a bank with river in its name", { accountName: "Riverside Credit Union" }, ["Riverside Credit Union", "CHECKING"]],
    ["the account type of the phone", { accountName: "Fidelity", accountType: "INVESTMENT" }, ["Fidelity", "INVESTMENT"]],
    ["money market", { accountName: "Ally", accountType: "MONEY_MARKET" }, ["Ally", "SAVINGS"]],
    ["savings by name", { accountName: "Emergency savings" }, ["Emergency savings", "SAVINGS"]],
  ])("%s", (_, d, want) => {
    const p = placeOf(d, PLACES);
    expect([p.name, p.goesTo]).toEqual(want);
  });
});

describe("splitting a paycheck", () => {
  it("comes to the net pay, to the cent", () => {
    expect(amounts(usualDeposits(SPLIT, 1650.45))).toEqual([["River", 500], ["Brokerage", 165.05], ["Checking", 985.4]]);
    expect(amounts(usualDeposits(SPLIT, 300))).toEqual([["River", 300], ["Checking", 0]]);
    expect(amounts(usualDeposits([river], 1650.45))).toEqual([["River", 500]]);
    expect(unassigned(usualDeposits([river], 1650.45), 1650.45)).toBe(1150.45);
    expect(usualDeposits([], 1650.45)).toEqual([]);
  });

  it("keeps the remainder following until its amount is typed", () => {
    const list = usualDeposits(SPLIT, 1000);
    expect(amounts(takeRest(list.map((d) => (d.id === "r" ? { ...d, amount: 700 } : d)), "c", 1000))).toEqual([["River", 700], ["Brokerage", 100], ["Checking", 200]]);
    // Opened again, and the net corrected.
    expect(amounts(depositsFrom(openSplit(list, SPLIT, 1000), SPLIT, 1100))).toEqual([["River", 500], ["Brokerage", 100], ["Checking", 500]]);
    expect(amounts(depositsFrom(null, SPLIT, 1100))).toEqual([]);
  });

  it("knows the usual accounts among an agent's", () => {
    const got = matchUsual([{ id: "1", accountName: "RIVER", amount: 500 }, { id: "2", accountName: "Old IRA", amount: 5 }, { id: "3", accountName: "x1234", amount: 1 }], SPLIT, PLACES);
    expect(got).toEqual([
      { id: "r", accountName: "River", goesTo: "BITCOIN", amount: 500 },
      { id: "2", accountName: "Old IRA", goesTo: "INVESTMENT", accountId: "ira", amount: 5 },
      { id: "3", accountName: "x1234", goesTo: "CHECKING", amount: 1 },
    ]);
  });

  it("knows an account by the bank its paystub prints", () => {
    const stub = [{ id: "1", accountName: "EXAMPLE BANK ****1234", amount: 500 }];
    const viaBank = { ...river, bankName: "Example Bank" };
    expect(matchUsual(stub, [viaBank, brokerage, rest], PLACES)).toEqual([{ id: "r", accountName: "River", goesTo: "BITCOIN", amount: 500 }]);
    // Two at the same bank: left for the person to say.
    expect(matchUsual(stub, [viaBank, { ...rest, bankName: "example bank" }], PLACES)[0].id).toBe("1");
  });
});

describe("what it adds up to", () => {
  const now = day(2026, 5, 20);
  const pay: SalaryConfig = {
    ...defaultSalaryConfig(), hourlyRate: 40, payFrequency: "BIWEEKLY", firstPaydayOfYearMillis: day(2026, 1, 9), directDeposits: SPLIT,
    paycheckLog: [log("old", day(2026, 4, 17), 1000), log("a", day(2026, 5, 1), 1000, usualDeposits(SPLIT, 1000)), log("b", day(2026, 5, 15), 2000, usualDeposits([river], 2000))],
  };

  it("totals the year by place, and says which paychecks don't tell", () => {
    const t = depositTotals(pay.paycheckLog!, PLACES);
    expect(t.places.map((p) => [p.name, p.goesTo, p.amount])).toEqual([["River", "BITCOIN", 1000], ["Checking", "CHECKING", 400], ["Brokerage", "INVESTMENT", 100]]);
    expect([t.unrecorded.map((e) => e.id), t.unassigned]).toEqual([["old"], 1500]);
    const filled = depositTotals(fillDeposits(pay, new Set(["old"])).paycheckLog!, PLACES);
    expect([filled.unrecorded, filled.places[0]!.amount]).toEqual([[], 1500]);
  });

  it("counts as saved in the budget, this month's only", () => {
    const { soFar, expected } = savedFromPay(pay, PLACES, now);
    expect(soFar).toBe(1100);
    // May has one more payday, the 29th.
    const net = calculatePaycheck({ ...pay, overtimeHours: 0 }, now).netPay;
    expect(expected).toBeCloseTo(1100 + 500 + net * 0.1, 1);
    const s = computeBudgetSummary({ config: { ...defaultBudgetConfig(), periodMonth: currentPeriodMonth() }, billCategoryTotals: {}, takeHome: 5000, bank: new Map([["SAVINGS", 50]]), savedFromPay: soFar });
    expect([savingsAmount(s), s.totalActual, s.remaining]).toEqual([1150, 1150, 3850]);
  });

  it("leaves River and the brokerage out of the checking forecast", () => {
    const net = calculatePaycheck({ ...pay, overtimeHours: 0 }, now).netPay;
    expect(netToChecking(pay, [], now)).toBeCloseTo(net * 0.9 - 500, 6);
    expect(netToChecking({ ...pay, directDeposits: [dep("r", "River", { amount: 500, accountType: "CHECKING" })] }, [], now)).toBeCloseTo(net - 500, 6);
  });
});

describe("on the server", () => {
  let server: TestServer;
  beforeEach(async () => void (server = await startServer({ golden: false })));
  afterEach(() => server.stop());

  it("is kept with the paycheck, and names the account by the server's id", async () => {
    const send = await server.signIn();
    const r = new Records("home", send);
    await r.list(["fiatlife/btc/", "fiatlife/salary"]);
    await r.save("fiatlife/btc/mine", JSON.stringify({ id: "mine", name: "Stack", sats: 5 }));
    const deposits = [{ id: "r", accountName: "Stack", goesTo: "BITCOIN" as const, accountId: "mine", amount: 500 }];
    await r.save("fiatlife/salary", JSON.stringify({ ...defaultSalaryConfig(), id: "s", directDeposits: [{ ...river, accountId: "mine" }], paycheckLog: [log("p", day(2026, 5, 1), 1000, deposits)] }));
    const wallet = (await send<{ btc_wallets: { id: string }[] }>("/households/home/btc-wallets")).btc_wallets[0]!.id;
    const row = (await send<{ paychecks: { deposits: { accountId: string }[] }[] }>("/households/home/paychecks")).paychecks[0]!;
    expect(wallet).not.toBe("mine");
    expect(row.deposits).toEqual([{ ...deposits[0], accountId: wallet }]);
    // Another tab sees the account by the id it has there.
    const other = new Records("home", send);
    const saved = parseSalaryRecord((await other.list(["fiatlife/salary"]))[0]!.plaintext!)!;
    expect([saved.directDeposits[0]!.accountId, saved.paycheckLog![0]!.deposits![0]!.accountId]).toEqual([wallet, wallet]);
  });
});
