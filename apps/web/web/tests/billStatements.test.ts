/** A utility bill an agent reads from its statement over MCP, added as the Bills screen does it. */
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { nextDueDateMillis, parseBillRecord, type Bill } from "../src/lib/bill";
import * as statements from "../src/lib/billStatements";
import { formatDateInputValue } from "../src/lib/dateInput";
import { api } from "../src/lib/server/api";
import { send } from "../src/lib/server/http";
import * as session from "../src/lib/server/session";
import { PASSWORD, startServer, type TestServer } from "./server";

let server: TestServer;
let token: string;
beforeEach(async () => {
  server = await startServer({ golden: false });
  vi.stubGlobal("fetch", server.browser());
  vi.stubGlobal("location", { origin: server.url });
  await session.signInWithPassword("sam", PASSWORD);
  session.openHousehold("home");
  ({ token } = await send<{ token: string }>("/auth/tokens", { json: { kind: "mcp", label: "Bill agent", scopes: ["read", "draft"], households: ["home"], allowed_visibilities: ["household", "private"] } }));
});
afterEach(() => {
  vi.unstubAllGlobals();
  server.stop();
});

const day = (n: number) => {
  const d = new Date();
  return formatDateInputValue(new Date(d.getFullYear(), d.getMonth(), d.getDate() + n).getTime());
};
const asAgent = (path: string, body: BodyInit) => fetch(`${server.url}${path}`, { method: "POST", headers: { Authorization: `Bearer ${token}`, "Content-Type": "application/json" }, body });
async function submit(args: object) {
  const r = await asAgent("/mcp", JSON.stringify({ jsonrpc: "2.0", id: 1, method: "tools/call", params: { name: "submit_bill_statement", arguments: { household: "home", ...args } } }));
  const { result } = (await r.json()) as { result: { isError: boolean; content: { text: string }[] } };
  expect(result.isError, result.content[0]!.text).toBe(false);
  return JSON.parse(result.content[0]!.text.split("\n")[1]!) as { attach_statement: { path: string } };
}
const bills = async () => (await api.listAppData(["fiatlife/bill/"])).map((r) => parseBillRecord(r.d_tag!, r.plaintext!)!.bill);
const dueOn = (b: Bill) => formatDateInputValue(nextDueDateMillis(b)!);

it("puts the bill on the statement's amount and date, then on to the next once paid early", async () => {
  await bills();
  const base = { id: "water", name: "City Water", billerName: "City of Springfield", amount: 50, subcategory: "WATER_SEWER", frequency: "MONTHLY", dueDay: Number(day(18).slice(8)), isRecurring: true, createdAt: Date.now() };
  await api.publishAppData({ d_tag: "fiatlife/bill/water", plaintext: JSON.stringify(base) });
  const a = await submit({ biller: "City of Springfield", kind: "WATER_SEWER", amount: "71.35", due_date: day(20), period_start: day(-40), period_end: day(-10), message: "Check the total" });
  expect((await asAgent(a.attach_statement.path, "%PDF-1.4 bill")).status).toBe(200);

  const [d] = await statements.listStatementDrafts();
  expect(d).toMatchObject({ from: "Bill agent", message: "Check the total", billId: null, biller: "City of Springfield", kind: "WATER_SEWER", file: { name: "statement.pdf" }, form: { amount: 71.35, dueDate: day(20) } });
  expect(await (await statements.draftStatementFile(d!.id)).text()).toBe("%PDF-1.4 bill");
  const water = statements.likelyBill(d!, await bills());
  expect(water).toBe("water");

  // The person corrects the amount, then adds it.
  await statements.addStatement(d!, water!, { ...d!.form, amount: 71.53 });
  expect(await statements.listStatementDrafts()).toEqual([]);
  const [b] = await bills();
  expect([b!.amount, dueOn(b!)]).toEqual([71.53, day(20)]);
  const [s] = await statements.listStatements("water");
  expect(s).toMatchObject({ amount: 71.53, dueDate: day(20), periodStart: day(-40), file: { name: "statement.pdf" } });
  expect(await (await statements.statementFile(s!)).text()).toBe("%PDF-1.4 bill");

  // Marked paid today, as the pay dialog does it: the web app's own rule moves on too.
  const now = Date.now();
  await api.publishAppData({ d_tag: "fiatlife/bill/water", plaintext: JSON.stringify({ ...b, isPaid: true, lastPaidDate: now, paymentHistory: [{ date: now, amount: 71.53 }] }) });
  const [paid] = await bills();
  expect(paid!.isPaid).toBe(true);
  expect(dueOn(paid!) > day(40)).toBe(true);

  // The same date twice is refused in plain words, and keeps waiting.
  await submit({ biller: "City of Springfield", amount: "9", due_date: day(20) });
  const [again] = await statements.listStatementDrafts();
  await expect(statements.addStatement(again!, "water", again!.form)).rejects.toThrow("already has a statement due that day");
  expect(await statements.listStatementDrafts()).toHaveLength(1);
});

it("guesses a bill only when one fits", () => {
  const bill = (id: string, name: string, billerName = "") => ({ id, name, billerName, amount: 1, frequency: "MONTHLY" }) as Bill;
  const from = (biller: string, billId: string | null = null) => ({ biller, billId }) as statements.StatementDraft;
  const list = [bill("a", "Electric", "Duke Energy"), bill("b", "Gas", "Piedmont Natural Gas"), bill("c", "Duke Energy")];
  expect(statements.likelyBill(from("Piedmont Natural Gas"), list)).toBe("b");
  expect(statements.likelyBill(from("DUKE ENERGY CAROLINAS"), list)).toBeNull();
  expect(statements.likelyBill(from("DUKE ENERGY CAROLINAS"), list.slice(0, 2))).toBe("a");
  expect(statements.likelyBill(from("", "b"), list)).toBe("b");
  expect(statements.likelyBill(from("City Water"), list)).toBeNull();
});
