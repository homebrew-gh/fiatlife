/** The household's one budget: two people's edits, personal spending, and take-home for both. */
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { computeBudgetSummary, mergeBudget, parseBudgetRecord, personalKey, setCategoryBudget, type BudgetConfig } from "../src/lib/budget";
import { householdTakeHome } from "../src/lib/householdBudget";
import { computeMonthlyTakeHome, defaultSalaryConfig } from "../src/lib/salary";
import { Records } from "../src/lib/server/records";
import type { Row } from "../src/lib/server/map";
import { startServer, type Sender, type TestServer } from "./server";

const TAG = "fiatlife/budget";
const MONTH = new Date().toLocaleDateString("en-CA").slice(0, 7);
const budget = (periodMonth: string, lines: Record<string, [number, number]>): BudgetConfig => ({
  id: "b", periodMonth, updatedAt: 0, categoryBudgets: Object.entries(lines).map(([key, [target, manualSpent]]) => ({ key, kind: "variable" as const, target, manualSpent })),
});
const lines = (c: BudgetConfig) => Object.fromEntries(c.categoryBudgets.map((l) => [l.key, [l.target, l.manualSpent]]));

describe("putting one person's edits onto the latest budget", () => {
  const was = budget("2026-05", { DINING: [100, 40], GROCERIES: [500, 300] });
  it("keeps the other person's lines", () => {
    const base = budget("2026-05", { DINING: [150, 40], GROCERIES: [500, 300], MISC: [20, 5] });
    const now = budget("2026-05", { DINING: [100, 40], GROCERIES: [600, 300], SHOPPING: [80, 0] });
    expect(lines(mergeBudget(base, was, now, "2026-05"))).toEqual({ DINING: [150, 40], GROCERIES: [600, 300], MISC: [20, 5], SHOPPING: [80, 0] });
  });
  it("counts what both spent on one line", () => {
    const base = budget("2026-05", { DINING: [100, 40], GROCERIES: [500, 350.1] });
    const now = budget("2026-05", { DINING: [100, 40], GROCERIES: [500, 320.2] });
    expect(lines(mergeBudget(base, was, now, "2026-05")).GROCERIES).toEqual([500, 370.3]);
    expect(lines(mergeBudget(base, was, budget("2026-05", { DINING: [100, 0], GROCERIES: [500, 0] }), "2026-05"))).toEqual({ DINING: [100, 0], GROCERIES: [500, 50.1] });
  });
  it("a new month starts at zero once, whoever opens it first", () => {
    // The screen rolled over on loading: that isn't an edit.
    const rolled = budget("2026-06", { DINING: [100, 0], GROCERIES: [500, 25] });
    expect(mergeBudget(was, was, rolled, "2026-06")).toMatchObject({ periodMonth: "2026-06" });
    expect(lines(mergeBudget(was, was, rolled, "2026-06"))).toEqual({ DINING: [100, 0], GROCERIES: [500, 25] });
    const theirs = budget("2026-06", { DINING: [100, 12], GROCERIES: [500, 60] });
    expect(lines(mergeBudget(theirs, was, rolled, "2026-06"))).toEqual({ DINING: [100, 12], GROCERIES: [500, 85] });
    // A page left open since last month: what is added now belongs to this month.
    const late = budget("2026-05", { DINING: [100, 40], GROCERIES: [500, 320] });
    for (const base of [was, budget("2026-06", { DINING: [100, 0], GROCERIES: [500, 0] })]) {
      const m = mergeBudget(base, was, late, "2026-06");
      expect([m.periodMonth, lines(m).GROCERIES, lines(m).DINING]).toEqual(["2026-06", [500, 20], [100, 0]]);
    }
  });
});

describe("personal spending", () => {
  const people = [{ id: "u1", name: "Sam" }, { id: "u2", name: "Pat" }];
  const config = setCategoryBudget(setCategoryBudget(budget("2026-05", { DINING: [100, 40] }), personalKey("u1"), "variable", { target: 60, manualSpent: 10 }), personalKey("u2"), "variable", { target: 70 });
  it("is a line for each person, in the totals", () => {
    const s = computeBudgetSummary({ config, billCategoryTotals: {}, takeHome: 1000, people });
    expect(s.personalRows.map((r) => [r.label, r.target, r.actual])).toEqual([["Sam's personal spending", 60, 10], ["Pat's personal spending", 70, 0]]);
    expect([s.totalTarget, s.totalActual, s.unbudgeted]).toEqual([230, 50, 770]);
  });
  it("isn't there for someone alone, unless it was used", () => {
    expect(computeBudgetSummary({ config: budget("2026-05", {}), billCategoryTotals: {}, takeHome: 0, people: [people[0]!] }).personalRows).toEqual([]);
    expect(computeBudgetSummary({ config: budget("2026-05", {}), billCategoryTotals: {}, takeHome: 0 }).personalRows).toEqual([]);
    expect(computeBudgetSummary({ config, billCategoryTotals: {}, takeHome: 0, people: [people[0]!] }).totalTarget).toBe(160);
  });
});

it("take-home is everyone's shared pay, and says whose is missing", () => {
  const pay = { ...defaultSalaryConfig(), hourlyRate: 30 };
  const one = computeMonthlyTakeHome(pay).totalTakeHome;
  expect(one).toBeGreaterThan(0);
  const pat = (p: typeof pay | null) => [{ userId: "u2", name: "Pat", pay: p }];
  expect(householdTakeHome(pay, pat(pay))).toEqual({ takeHome: expect.closeTo(one * 2, 6), missing: [] });
  expect(householdTakeHome(defaultSalaryConfig(), pat(pay))).toEqual({ takeHome: expect.closeTo(one, 6), missing: [] });
  expect(householdTakeHome(pay, pat(null))).toEqual({ takeHome: expect.closeTo(one, 6), missing: ["Pat"] });
});

describe("two people on the server", () => {
  let server: TestServer;
  let sam: Sender, pat: Sender;
  afterEach(() => server.stop());
  const start = async (golden: boolean) => {
    server = await startServer({ golden });
    sam = await server.signIn();
    pat = await server.join(sam, "pat");
  };
  const open = async (send: Sender) => {
    const r = new Records("home", send);
    const read = async () => {
      const [x] = await r.list([TAG]);
      return x ? parseBudgetRecord(x.plaintext!)! : null;
    };
    return { r, read, was: await read(), save: (c: BudgetConfig, since?: BudgetConfig) => r.save(TAG, JSON.stringify(c), since && JSON.stringify(since)) };
  };
  const stored = async () => (await sam<{ monthly_budgets: Row[] }>("/households/home/monthly-budgets?limit=10")).monthly_budgets;

  describe("with an imported budget", () => {
    beforeEach(() => start(true));
    it("both open the same one, and edits at the same time are both kept", async () => {
      const [a, b] = [await open(sam), await open(pat)];
      expect(b.was).toEqual(a.was);
      const mine = setCategoryBudget(a.was!, "GROCERIES", "variable", { target: 611 });
      const theirs = setCategoryBudget(b.was!, "SHOPPING", "variable", { target: 77 });
      await Promise.all([a.save(mine, a.was!), b.save(theirs, b.was!)]);
      const all = lines((await a.read())!);
      expect([all.GROCERIES![0], all.SHOPPING![0]]).toEqual([611, 77]);
      expect((await stored()).length).toBe(1);
      // A second save from a page that hasn't seen the other's edit yet doesn't undo it.
      await b.save(setCategoryBudget(theirs, "MISC", "variable", { target: 9 }), theirs);
      expect(lines((await a.read())!)).toMatchObject({ GROCERIES: [611, expect.any(Number)], MISC: [9, 0] });
    });
    it("nothing changed, nothing sent", async () => {
      const a = await open(sam);
      const month = { ...a.was!, periodMonth: MONTH };
      await a.save(month, a.was!);
      const v = (await stored())[0]!.version;
      await a.save(month, month);
      expect((await stored())[0]!.version).toBe(v);
    });
  });

  it("two first budgets become one", async () => {
    await start(false);
    const [a, b] = [await open(sam), await open(pat)];
    expect([a.was, b.was]).toEqual([null, null]);
    const none = budget(MONTH, {});
    await Promise.all([a.save(budget(MONTH, { DINING: [50, 5] }), none), b.save(budget(MONTH, { DINING: [0, 7], MISC: [30, 0] }), none)]);
    expect((await stored()).length).toBe(1);
    expect(lines((await b.read())!)).toEqual({ DINING: [50, 12], MISC: [30, 0] });
  });
});
