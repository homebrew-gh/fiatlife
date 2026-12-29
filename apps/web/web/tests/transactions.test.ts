/** Bank transactions as the Spending screen uses them, against a real server. */
import { randomUUID } from "node:crypto";
import { createRequire } from "node:module";
import { join } from "node:path";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { computeBudgetSummary } from "../src/lib/budget";
import * as session from "../src/lib/server/session";
import * as tx from "../src/lib/transactions";
import { PASSWORD, startServer, type TestServer } from "./server";

// Vite doesn't know this module yet.
const { DatabaseSync } = createRequire(import.meta.url)("node:sqlite") as typeof import("node:sqlite");

const txn = (over: Partial<tx.Txn>): tx.Txn => ({
  id: "t", accountId: "a", accountName: "Checking", date: "2026-03-05", pending: false, amount: -10, name: "Shop", description: "SHOP 1", merchant: "shop",
  category: null, source: null, splits: null, billId: null, billAuto: false, marksNext: false, oldPrice: null, suggestedBill: null, accountShared: true, links: { business: null, project: null }, ...over,
});

describe("the figures", () => {
  it("a period is whole months, across a new year", () => {
    const jan = new Date(2027, 0, 31, 12).getTime();
    expect(tx.periodDays("this", jan)).toEqual({ from: "2027-01-01", to: "2027-01-31" });
    expect(tx.periodDays("last", jan)).toEqual({ from: "2026-12-01", to: "2026-12-31" });
    expect(tx.periodDays("quarter", jan)).toEqual({ from: "2026-11-01", to: "2027-01-31" });
    expect(tx.periodDays("year", jan)).toEqual({ from: "2027-01-01", to: "2027-01-31" });
  });
  it("adds up everyday spending by day: splits by part, refunds back, nothing else", () => {
    const list = [
      txn({ date: "2026-03-01", amount: -10.1, category: "GROCERIES" }),
      txn({ date: "2026-03-02", amount: -30, category: tx.SPLIT, splits: [{ category: "DINING", amount: 20.2 }, { category: "UTILITIES", amount: 9.8 }] }),
      txn({ date: "2026-03-04", amount: 5, category: "GROCERIES" }),
      txn({ date: "2026-03-04", amount: -500, category: "SAVINGS" }),
      txn({ date: "2026-03-04", amount: -500, category: tx.TRANSFER }),
      txn({ date: "2026-03-04", amount: -500 }),
      txn({ date: "2026-02-04", amount: -500, category: "GROCERIES" }),
    ];
    expect(tx.pace(list, "2026-03", 5)).toEqual([10.1, 30.3, 30.3, 25.3, 25.3]);
    expect(tx.totals(list).get("DINING")).toBe(20.2);
  });
  it("bank spending adds to a budget line's cash, and never to a bill's", () => {
    const config = { id: "b", periodMonth: "2026-03", updatedAt: 0, categoryBudgets: [{ key: "DINING", kind: "variable" as const, target: 100, manualSpent: 10.1 }] };
    const s = computeBudgetSummary({ config, billCategoryTotals: { UTILITIES: 120 }, takeHome: 1000, bank: new Map([["DINING", 20.2], ["UTILITIES", 60]]) });
    expect(s.variableRows.find((r) => r.key === "DINING")).toMatchObject({ actual: 30.3, manual: 10.1, bank: 20.2 });
    expect(s.billRows.find((r) => r.key === "UTILITIES")).toMatchObject({ actual: 120, manual: 0, bank: 60 });
  });
  it("a spreadsheet gets one row a part, and no formula from a bank's text", () => {
    const csv = tx.toCsv([txn({ name: '=1+1,"x"', amount: -30, category: tx.SPLIT, splits: [{ category: "DINING", amount: 20 }, { category: "MISC", amount: 10 }] })], tx.categoryNames([]));
    expect(csv.split("\r\n").slice(1, 3)).toEqual([`2026-03-05,"'=1+1,""x""",SHOP 1,Dining Out,Checking,-20.00,`, `2026-03-05,"'=1+1,""x""",SHOP 1,Miscellaneous,Checking,-10.00,`]);
  });
});

describe("on a server", () => {
  let server: TestServer;
  beforeEach(async () => {
    server = await startServer({ golden: false });
    vi.stubGlobal("fetch", server.browser());
    vi.stubGlobal("location", { origin: server.url });
    await session.signInWithPassword("sam", PASSWORD);
    session.openHousehold("home");
  });
  afterEach(() => {
    vi.unstubAllGlobals();
    server.stop();
  });

  it("sorts by hand, by rule and in parts, and reads it all back", async () => {
    const sam = await server.signIn();
    const account = await sam<{ id: string }>("/households/home/bank-accounts", { json: { name: "Checking", account_type: "CHECKING", balance: "100", visibility: "household" } });
    const { from, to } = tx.periodDays("this", Date.now());
    // As a bank sync leaves them (server/tests/transactions.rs covers the sync itself).
    const db = new DatabaseSync(join(server.data, "fiatlife.db"));
    db.exec("PRAGMA busy_timeout = 5000");
    const add = db.prepare(
      `INSERT INTO bank_transactions (id, household_id, account_type, account_id, external_id, date, pending, amount, description, payee, memo, merchant, created_utc)
       SELECT ?, id, 'bank_account', ?, ?, ?, 0, ?, 'CORNER MARKET 12', 'Corner Market', '', 'corner market', '2026-01-01T00:00:00.000Z' FROM households`,
    );
    // More than one page of them.
    db.exec("BEGIN");
    for (let i = 0; i < 501; i++) add.run(randomUUID(), account.id, `x${i}`, from, i === 0 ? "-30.00" : "-0.10");
    db.exec("COMMIT");
    db.close();

    const list = () => tx.listTransactions({ from, to });
    const all = await list();
    expect(all).toHaveLength(501);
    expect(new Set(all.map((t) => t.id)).size).toBe(501);
    const big = all.find((t) => t.amount === -30)!;
    expect(big).toMatchObject({ name: "Corner Market", accountName: "Checking", category: null, source: null, splits: null, suggestedBill: null });

    await tx.split(big.id, [{ category: "DINING", amount: 20.5 }, { category: "MISC", amount: 9.5 }]);
    const small = all.find((t) => t.amount !== -30)!;
    await tx.categorize([small.id], "SHOPPING");
    const rule = await tx.saveRule("Corner Market", "GROCERIES");
    expect(await tx.listRules()).toMatchObject([{ id: rule.id, merchant: "corner market", category: "GROCERIES", count: 499 }]);

    const after = await list();
    expect(after.filter(tx.needsLook)).toEqual([]);
    expect(after.find((t) => t.id === small.id)).toMatchObject({ category: "SHOPPING", source: "person" });
    const sums = { DINING: 20.5, MISC: 9.5, SHOPPING: 0.1, GROCERIES: 49.9 };
    expect(Object.fromEntries(tx.totals(after))).toEqual(sums);
    // The server's own sums say the same.
    const months = await tx.listSpending(6);
    expect(months).toHaveLength(6);
    expect(Object.fromEntries(months[5]!.categories)).toEqual(sums);
    expect(await tx.listBatches()).toEqual([]);

    // A bill the bank's words don't name is picked by hand, and its new price kept on request.
    const bill = await sam<{ id: string }>("/households/home/bills", { json: { name: "Films", amount: "25", subcategory: "STREAMING", due_day: 1 } });
    const one = async () => (await tx.getTransaction(big.id))!;
    await tx.setBill(big.id, bill.id);
    expect(await one()).toMatchObject({ billId: bill.id, billAuto: false, marksNext: true, oldPrice: 25 });
    expect(tx.needsLook(await one())).toBe(true);
    await tx.setPrice(big.id, true);
    expect((await one()).oldPrice).toBeNull();
    expect(await sam(`/households/home/bills/${bill.id}`, {})).toMatchObject({ amount: "30.00" });
    await tx.setBill(big.id, null);
    expect(await one()).toMatchObject({ billId: null, marksNext: false, suggestedBill: null });

    await tx.deleteRule(rule.id);
    expect(await tx.listRules()).toEqual([]);
  });
});
