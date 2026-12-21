/** Two people in one household: whose is whose, what is shared, and what someone else pays. */
import { afterAll, beforeAll, describe, expect, it } from "vitest";
import { carriedAmount, carriedBill, monthlyEquivalent, parseBillRecord, type Bill } from "../src/lib/bill";
import { computeDashboardState } from "../src/lib/dashboard";
import { Records } from "../src/lib/server/records";
import { calculatePaycheck, defaultSalaryConfig, parseSalaryRecord } from "../src/lib/salary";
import type { Row } from "../src/lib/server/map";
import { startServer, type Sender, type TestServer } from "./server";

const BILLS = "fiatlife/bill/";
const bill = (over: Partial<Bill>): Bill => ({ id: "b", name: "Phone", amount: 90, subcategory: "PHONE", frequency: "MONTHLY", dueDay: 5, isRecurring: true, ...over });

describe("what the household carries", () => {
  it.each([
    [{}, 90],
    [{ coverage: "none" }, 90],
    [{ coverage: "full" }, 0],
    [{ coverage: "partial", coveredAmount: 30.1 }, 59.9],
    [{ coverage: "partial", coveredAmount: 200 }, 0],
  ] as [Partial<Bill>, number][])("%o is %d", (over, want) => {
    expect(carriedAmount(bill(over), 90)).toBeCloseTo(want, 6);
    expect(monthlyEquivalent(carriedBill(bill(over)))).toBeCloseTo(want, 6);
  });

  it("a card's minimum counts the same way", () => {
    const card = bill({ amount: 1, creditCardDetails: { currentBalance: 1000, apr: 0, minimumPaymentType: "FIXED", minimumPaymentValue: 40 }, coverage: "partial", coveredAmount: 15 });
    expect(monthlyEquivalent(carriedBill(card))).toBe(25);
  });

  it("the home page's bills leave out the covered part, and still list the bill in full", () => {
    const now = new Date(2026, 11, 3).getTime();
    const items = [bill({ id: "a", coverage: "full" }), bill({ id: "b" })].map((b) => ({ bill: b, source: "NATIVE" as const, dTag: "", isCypherLog: false }));
    const d = computeDashboardState({ salary: null, calculation: null, bills: items, goals: [], now });
    expect(d.monthlyBills).toBe(90);
    expect(d.upcomingBills.map((b) => b.amount)).toEqual([90, 90]);
  });
});

it("combined take-home adds what the others share", () => {
  const now = new Date(2026, 11, 3).getTime();
  const pay = { ...defaultSalaryConfig(), hourlyRate: 30 };
  const home = (salary: typeof pay | null, othersPay: (typeof pay)[]) => computeDashboardState({ salary, calculation: salary && calculatePaycheck(salary), bills: [], goals: [], now, othersPay }).takeHomePay;
  const one = home(pay, []);
  expect(one).toBeGreaterThan(0);
  expect(home(pay, [pay])).toBeCloseTo(one * 2, 6);
  expect(home(null, [pay])).toBeCloseTo(one, 6);
});

describe("two people on the server", () => {
  let server: TestServer;
  let sam: Sender, pat: Sender, patId: string, samId: string;
  beforeAll(async () => {
    server = await startServer();
    sam = await server.signIn();
    pat = await server.join(sam, "pat");
    [samId, patId] = await Promise.all([sam, pat].map(async (s) => (await s<{ id: string }>("/me/profile")).id)) as [string, string];
  });
  afterAll(() => server.stop());

  it("each sees whose a record is", async () => {
    const [a, b] = [new Records("home", sam), new Records("home", pat)];
    for (const r of [a, b]) {
      const [x] = await r.list(["fiatlife/cash/"]);
      expect(r.person("cash_holding", x!.d_tag!.split("/").pop()!)).toBe(samId);
    }
  });

  it("a bill is the tagged person's, and the tag and cover are kept by a save from any screen", async () => {
    const r = new Records("home", sam);
    const read = async () => (await r.list([BILLS])).map((x) => parseBillRecord(x.d_tag!, x.plaintext!)!.bill).find((b) => b.name === "Electric")!;
    const b = await read();
    await r.save(BILLS + b.id, JSON.stringify({ ...b, personUserId: patId, coverage: "partial", coveredAmount: 20, coveredBy: "Son" }));
    const now = await read();
    expect(now).toMatchObject({ personUserId: patId, coverage: "partial", coveredAmount: 20, coveredBy: "Son" });
    expect(r.person("bill", b.id)).toBe(patId);
    await r.save(BILLS + b.id, JSON.stringify({ ...now, notes: "x" }));
    expect(await read()).toMatchObject({ personUserId: patId, coveredBy: "Son", notes: "x" });
    // Back to nothing covered: the amount goes with it.
    await r.save(BILLS + b.id, JSON.stringify({ ...(await read()), coverage: "none", coveredAmount: null, coveredBy: "" }));
    expect((await read()).coverage).toBe("none");
  });

  it("the other person's pay can be read when shared, and never saved over", async () => {
    const r = new Records("home", pat);
    expect(await r.list(["fiatlife/salary"])).toEqual([]);
    const pay = parseSalaryRecord(JSON.stringify(await r.payOf(samId)))!;
    expect([pay.hourlyRate, pay.paycheckLog!.length]).toEqual([42.5, 2]);
    // Pat's first save makes Pat's own, and leaves Sam's alone.
    await r.save("fiatlife/salary", JSON.stringify({ ...pay, id: "pats", hourlyRate: 30, paycheckLog: [], payRateHistory: [] }));
    const all = (await sam<{ paycheck_settings: Row[] }>("/households/home/paycheck-settings?limit=10")).paycheck_settings;
    expect(all.map((x) => [x.owner_user_id, x.hourly_rate]).sort()).toEqual([[patId, "30.00"], [samId, "42.50"]].sort());
  });

  it("a joint account is marked by its owner, and is then nobody's alone", async () => {
    const r = new Records("home", sam);
    await r.list(["fiatlife/settings/bank/", "fiatlife/cash/"]);
    const cash = r.own("cash_holding", samId)[0]!;
    expect(cash).toEqual({ id: expect.any(String), name: "Safe", joint: false, shared: true });
    expect(r.person("cash_holding", cash.id)).toBe(samId);
    await r.setJoint("cash_holding", cash.id, true);
    expect(r.person("cash_holding", cash.id)).toBeUndefined();
    expect(r.own("cash_holding", samId)[0]!.joint).toBe(true);
    const other = new Records("home", pat);
    await other.list(["fiatlife/cash/"]);
    expect([other.person("cash_holding", cash.id), other.own("cash_holding", patId)]).toEqual([undefined, []]);
    // An edit from its screen keeps the mark.
    const [x] = await r.list(["fiatlife/cash/"]);
    await r.save(x!.d_tag!, JSON.stringify({ ...JSON.parse(x!.plaintext!), amount: 401 }));
    expect(r.own("cash_holding", samId)[0]!.joint).toBe(true);
    await r.setJoint("cash_holding", cash.id, false);
    expect(r.person("cash_holding", cash.id)).toBe(samId);
  });

  it("what isn't shared isn't there", async () => {
    await sam("/households/home/share", { method: "POST", json: { types: ["paycheck_settings", "cash_holding"], visibility: "private" } });
    const r = new Records("home", pat);
    expect(await r.payOf(samId)).toBeNull();
    expect(await r.list(["fiatlife/cash/"])).toEqual([]);
  });

  it("a payment on an account kept private saves as before", async () => {
    await sam("/households/home/share", { method: "POST", json: { types: ["bank_account"], visibility: "private" } });
    const r = new Records("home", pat);
    const b = (await r.list([BILLS])).map((x) => parseBillRecord(x.d_tag!, x.plaintext!)!.bill).find((x) => x.name === "Electric")!;
    expect(b.payFromBankAccountId).toBeNull();
    await r.save(BILLS + b.id, JSON.stringify({ ...b, notes: "from Pat" }));
    const row = (await sam<{ bills: Row[] }>("/households/home/bills?limit=100")).bills.find((x) => x.name === "Electric")!;
    expect(row.pay_from_bank_account_id).toEqual(expect.any(String));
  });
});
