/** The translation between the screens and the server, against a real server. */
import { spawnSync } from "node:child_process";
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { parseBankAccountRecord } from "../src/lib/bankAccount";
import { parseBillRecord, type Bill } from "../src/lib/bill";
import { parseBillerRecord } from "../src/lib/biller";
import { parseBitcoinWalletRecord } from "../src/lib/bitcoin";
import { parseBudgetRecord } from "../src/lib/budget";
import { parseCreditAccountRecord } from "../src/lib/creditAccount";
import { parseGoalRecord } from "../src/lib/goal";
import { parsePhysicalCashRecord } from "../src/lib/physicalCash";
import { parseSalaryRecord, type SalaryConfig } from "../src/lib/salary";
import type { Send } from "../src/lib/server/http";
import type { Json, Row } from "../src/lib/server/map";
import { Records } from "../src/lib/server/records";
import { GOLDEN, startServer, type Sender, type TestServer } from "./server";

let server: TestServer;
let send: Sender;
beforeEach(async () => {
  server = await startServer();
  send = await server.signIn();
});
afterEach(() => server.stop());

/** A tab: its own copy of the records, and a log of what it wrote. */
function tab(before?: (path: string, opts: Send) => void) {
  const writes: { method: string; path: string; json: Json }[] = [];
  const r = new Records("home", async <T>(path: string, opts: Send = {}) => {
    before?.(path, opts);
    const out = await send<T>(path, opts);
    if (opts.method) writes.push({ method: opts.method, path: path.replace("/households/home/", ""), json: (opts.json ?? {}) as Json });
    return out;
  });
  return { r, writes };
}
const rows = async (plural: string) => (await send<Record<string, Row[]>>(`/households/home/${plural}?limit=200`))[plural.replace(/-/g, "_")]!;

type Rec = { d_tag?: string | null; plaintext?: string | null };
const BILLS = "fiatlife/bill/";
const readBill = (l: Rec[], name: string) => l.map((x) => parseBillRecord(x.d_tag!, x.plaintext!)!).find((x) => x.bill.name === name)!.bill;
const saveBill = (r: Records, b: Bill) => r.save(BILLS + b.id, JSON.stringify(b));
const loadSalary = async (r: Records) => parseSalaryRecord((await r.list(["fiatlife/salary"]))[0]!.plaintext!)!;
const saveSalary = (r: Records, s: SalaryConfig) => r.save("fiatlife/salary", JSON.stringify(s));

const day = (v: unknown) => (typeof v === "number" ? new Date(v).toLocaleDateString("en-CA") : v);
const cents = (v: unknown) => (typeof v === "number" ? Math.round(v * 100) : v);

/** Every golden record, by screen address prefix, with how its screen reads it. */
const TYPES: [string, string, (t: string, p: string) => unknown][] = [
  ["bill", BILLS, (t, p) => parseBillRecord(t, p)?.bill],
  ["biller", "fiatlife/biller/", parseBillerRecord],
  ["btc", "fiatlife/btc/", parseBitcoinWalletRecord],
  ["budget", "fiatlife/budget", (_t, p) => parseBudgetRecord(p)],
  ["cash", "fiatlife/cash/", parsePhysicalCashRecord],
  ["credit", "fiatlife/credit/", parseCreditAccountRecord],
  ["goal", "fiatlife/goal/", parseGoalRecord],
  ["salary", "fiatlife/salary", (_t, p) => parseSalaryRecord(p)],
  ["settings/bank", "fiatlife/settings/bank/", parseBankAccountRecord],
];

describe("what the screens see", () => {
  const exported = JSON.parse(spawnSync("unzip", ["-p", GOLDEN, "records.json"], { encoding: "utf8" }).stdout) as {
    types: Record<string, { d_tag: string; status: string; data: Json }[]>;
  };
  /** Compare as a person would see it: names for links, days for dates, cents for money. */
  const plain = (rec: unknown, name: (id: string) => string): unknown => {
    const walk = (v: unknown, k: string): unknown => {
      if (Array.isArray(v)) return v.map((x) => walk(x, ""));
      if (v && typeof v === "object")
        return Object.fromEntries(
          Object.entries(v)
            .filter(([key, x]) => x != null && x !== "" && !["createdAt", "updatedAt", "normalizedName"].includes(key))
            .map(([key, x]) => [key, walk(x, key)]),
        );
      if (/^(id|linked\w*Id|payFrom\w*Id)$/.test(k)) return name(String(v));
      if (/^(date|targetDate|payDate|effectiveDate|lastPaidDate|\w+Millis)$/.test(k)) return day(v);
      if (/(amount|Amount|Balance|balance)$/.test(k)) return cents(v);
      return v;
    };
    return walk(rec, "");
  };

  const held = (parsed: unknown, raw: unknown): unknown => {
    if (Array.isArray(parsed) && Array.isArray(raw)) return parsed.map((x, i) => held(x, raw[i]));
    if (!parsed || typeof parsed !== "object" || !raw || typeof raw !== "object") return parsed;
    return Object.fromEntries(Object.entries(parsed).filter(([k]) => k in raw).map(([k, v]) => [k, held(v, (raw as Json)[k])]));
  };

  it.each(TYPES)("%s: the same as the old app read from the export", async (type, prefix, parse) => {
    const { r } = tab();
    // Load the lot, so links can be named.
    const names = new Map<string, string>();
    for (const [, p, ps] of TYPES) for (const x of await r.list([p])) {
      const rec = ps(x.d_tag!, x.plaintext!) as { id: string; name?: string };
      if (rec.name) names.set(rec.id, rec.name);
    }
    for (const l of Object.values(exported.types)) for (const x of l) if (x.data?.name && x.data.id) names.set(String(x.data.id), String(x.data.name));
    const name = (id: string) => names.get(id) ?? id;
    const got = (await r.list([prefix])).map((x) => plain(parse(x.d_tag!, x.plaintext!), name) as Json);
    // Only what the export holds: for a field it lacks the two old apps filled in different defaults,
    // and the import took Android's (SCHEMA §8.4).
    const want = exported.types[type]!
      .filter((x) => x.status === "live")
      .map((x) => plain(held(parse(x.d_tag, JSON.stringify(x.data)), x.data), name) as Json);
    for (const w of want) {
      // A budget's id was never shown, and a salary's is its row's.
      if (type === "budget" || type === "salary") delete w.id;
      // This bill is paid from an account that isn't in the export; there is nothing to show.
      if (w.payFromBankAccountId === "bank-old") delete w.payFromBankAccountId;
    }
    const byDay = (l: Json[]) => l.map((x) => (x.paycheckLog ? { ...x, paycheckLog: [...(x.paycheckLog as Json[])].sort((a, b) => (String(a.payDate) < String(b.payDate) ? -1 : 1)) } : x));
    expect(want.length).toBeGreaterThan(0);
    // CypherLog's subscriptions came in as bills, so there may be more bills than the export had.
    if (type !== "bill") expect(got).toHaveLength(want.length);
    for (const w of byDay(want)) expect(byDay(got).find((g) => g.name === w.name)).toMatchObject(w);
  });

  it("the settings", async () => {
    const { r } = tab();
    expect(JSON.parse((await r.list(["fiatlife/settings/app"]))[0]!.plaintext!)).toMatchObject({ flags: { hideCents: "true" } });
  });
});

describe("saving", () => {
  it.each(TYPES)("%s: saving what was loaded writes nothing", async (_type, prefix, parse) => {
    const { r, writes } = tab();
    for (const x of await r.list([prefix])) await r.save(x.d_tag!, JSON.stringify(parse(x.d_tag!, x.plaintext!)));
    expect(writes).toEqual([]);
  });

  it("sends only the fields that changed", async () => {
    const { r, writes } = tab();
    const b = readBill(await r.list([BILLS]), "Electric");
    await saveBill(r, { ...b, amount: 130.05, notes: "" });
    expect(writes.map((w) => w.json)).toEqual([{ amount: "130.05", notes: null, expected_version: expect.any(Number) }]);
  });

  it("the screen it came from saves again and again", async () => {
    const { r } = tab();
    const b = readBill(await r.list([BILLS]), "Electric");
    for (const amount of [1, 2, 3]) await saveBill(r, { ...b, amount });
    expect((await rows("bills")).find((x) => x.name === "Electric")).toMatchObject({ amount: "3.00" });
  });

  it("two people's edits: the second is refused, and nothing of the first is lost", async () => {
    const [a, b] = [tab(), tab()];
    const [ba, bb] = [readBill(await a.r.list([BILLS]), "Electric"), readBill(await b.r.list([BILLS]), "Electric")];
    await saveBill(a.r, { ...ba, amount: 200 });
    await expect(saveBill(b.r, { ...bb, notes: "mine" })).rejects.toMatchObject({ status: 409 });
    expect((await rows("bills")).find((x) => x.name === "Electric")).toMatchObject({ amount: "200.00", notes: "Paper bill" });
  });

  it("a new record keeps its id for this tab, and is shared with the household", async () => {
    const { r } = tab();
    const b = readBill(await r.list([BILLS]), "Electric");
    const id = crypto.randomUUID();
    await saveBill(r, { ...b, id, name: "Water", paymentHistory: [], attachmentHashes: [], statementEntries: [], linkedBillerId: null });
    expect(readBill(await r.list([BILLS]), "Water").id).toBe(id);
    expect((await rows("bills")).find((x) => x.name === "Water")).toMatchObject({ visibility: "household", external_id: `client:${id}` });
  });

  it("a new debt and its new bill end up linked both ways", async () => {
    const { r } = tab();
    const card = parseCreditAccountRecord("", (await r.list(["fiatlife/credit/"]))[0]!.plaintext!)!;
    const bill = readBill(await r.list([BILLS]), "Card payment");
    const [cid, bid] = [crypto.randomUUID(), crypto.randomUUID()];
    await r.save(`fiatlife/credit/${cid}`, JSON.stringify({ ...card, id: cid, name: "New card", linkedBillId: bid }));
    await saveBill(r, { ...bill, id: bid, name: "New card payment", linkedCreditAccountId: cid });
    const c = (await rows("credit-accounts")).find((x) => x.name === "New card")!;
    const b = (await rows("bills")).find((x) => x.name === "New card payment")!;
    expect([c.payment_bill_id, b.credit_account_id]).toEqual([b.id, c.id]);
    // After a reload the screens find each other by the ids they gave.
    expect(readBill(await r.list([BILLS]), "New card payment").linkedCreditAccountId).toBe(cid);
    const cards = (await r.list(["fiatlife/credit/"])).map((x) => parseCreditAccountRecord("", x.plaintext!)!);
    expect(cards.find((x) => x.id === cid)!.linkedBillId).toBe(bid);
  });

  it("deletes", async () => {
    const { r } = tab();
    const [x] = await r.list(["fiatlife/cash/"]);
    await r.save(x!.d_tag!, JSON.stringify({ deleted: true }));
    expect(await rows("cash-holdings")).toEqual([]);
  });

  it("the settings, without losing what this build doesn't know", async () => {
    const { r } = tab();
    await r.list(["fiatlife/settings/app"]);
    await r.save("fiatlife/settings/app", JSON.stringify({ flags: { hideCents: "false" }, blossomUrl: "https://x.example", updatedAt: 1 }));
    await r.save("fiatlife/settings/app", JSON.stringify({ other: 1 }));
    const { preferences } = await send<{ preferences: Json }>("/households/home/preferences");
    expect(preferences).toMatchObject({ flags: { hideCents: "false" }, other: 1 });
    expect(preferences).not.toHaveProperty("blossomUrl");
  });
});

describe("payments", () => {
  const paid = (b: Bill, date: number, amount: number): Bill => ({ ...b, isPaid: true, lastPaidDate: date, paymentHistory: [...(b.paymentHistory ?? []), { date, amount }] });
  const JAN5 = new Date(2027, 0, 5, 9).getTime();

  it("paying a bill is one write", async () => {
    const { r, writes } = tab();
    const b = readBill(await r.list([BILLS]), "Electric");
    await saveBill(r, paid(b, JAN5, 99.5));
    expect(writes).toEqual([{ method: "POST", path: expect.stringMatching(/^bills\/.+\/pay$/), json: { paid_date: "2027-01-05", amount: "99.50", expected_version: expect.any(Number) } }]);
    const now = readBill(await r.list([BILLS]), "Electric");
    expect([now.isPaid, day(now.lastPaidDate), now.paymentHistory!.length]).toEqual([true, "2027-01-05", 3]);
  });

  it("two payments of the same day and amount are both kept, and one can go", async () => {
    const { r } = tab();
    let b = readBill(await r.list([BILLS]), "Electric");
    b = { ...b, paymentHistory: [...(b.paymentHistory ?? []), { date: JAN5, amount: 10 }, { date: JAN5, amount: 10 }] };
    await saveBill(r, b);
    expect((await rows("bill-payments")).filter((p) => p.amount === "10.00")).toHaveLength(2);
    await saveBill(r, { ...b, paymentHistory: b.paymentHistory!.slice(0, -1) });
    expect((await rows("bill-payments")).filter((p) => p.amount === "10.00")).toHaveLength(1);
  });

  it("a payment someone else logged survives this tab's next save", async () => {
    const { r } = tab();
    const b = readBill(await r.list([BILLS]), "Electric");
    const row = (await rows("bills")).find((x) => x.name === "Electric")!;
    await send("/households/home/bill-payments", { method: "POST", json: { bill_id: row.id, paid_date: "2026-11-11", amount: "7.77" } });
    const mine = paid(b, JAN5, 99.5);
    await saveBill(r, mine);
    await saveBill(r, { ...mine, notes: "again" });
    expect((await rows("bill-payments")).filter((p) => p.amount === "7.77")).toHaveLength(1);
  });
});

describe("the paycheck", () => {
  it("a changed, a removed and a new paycheck are three writes", async () => {
    const { r, writes } = tab();
    const s = await loadSalary(r);
    const [p1, p2] = ["p1", "p2"].map((id) => s.paycheckLog!.find((p) => p.id === id)!);
    await saveSalary(r, { ...s, paycheckLog: [{ ...p1!, netPay: 2500 }, { ...p2!, id: "p3", grossPay: 1 }] });
    expect(writes.map((w) => [w.method, w.path.split("/")[0]])).toEqual([["DELETE", "paychecks"], ["PATCH", "paychecks"], ["POST", "paychecks"]]);
    expect((await loadSalary(r)).paycheckLog!.map((p) => [p.id, p.netPay]).sort()).toEqual([["p1", 2500], ["p3", 2510.33]]);
  });

  it("the stub stays on its paycheck", async () => {
    const { r } = tab();
    const s = await loadSalary(r);
    await saveSalary(r, { ...s, paycheckLog: s.paycheckLog!.map((p) => ({ ...p, notes: "seen" })) });
    const stub = (await rows("paychecks")).flatMap((p) => p.files ?? []);
    expect(stub.map((f) => [f.role, f.name])).toEqual([["paystub", "stub.pdf"]]);
    expect(r.filePath(stub[0]!.sha256) === undefined).toBe(stub[0]!.status !== "stored");
  });
});

describe("when something goes wrong", () => {
  it("nothing is saved over records that never loaded", async () => {
    const { r, writes } = tab();
    await expect(saveSalary(r, { ...parseSalaryRecord("{}")!, id: "x" })).rejects.toThrow(/reload/i);
    await expect(r.save("fiatlife/settings/app", JSON.stringify({ flags: {} }))).rejects.toThrow(/reload/i);
    expect(writes).toEqual([]);
  });

  it("a reload that fails half way leaves this tab's old copy to compare with", async () => {
    let broken = false;
    const { r } = tab((path) => {
      if (broken && path.includes("bill-payments")) throw new Error("offline");
    });
    const b = readBill(await r.list([BILLS]), "Electric");
    const other = tab();
    await saveBill(other.r, { ...readBill(await other.r.list([BILLS]), "Electric"), amount: 200 });
    broken = true;
    await expect(r.list([BILLS])).rejects.toThrow("offline");
    broken = false;
    // The screen still shows the old bill, so its save must not undo the other tab's.
    await expect(saveBill(r, { ...b, notes: "mine" })).rejects.toMatchObject({ status: 409 });
    expect((await rows("bills")).find((x) => x.name === "Electric")).toMatchObject({ amount: "200.00" });
  });

  it("a payment whose answer was lost isn't logged twice", async () => {
    let lose = true;
    const r = new Records("home", async <T>(path: string, opts: Send = {}) => {
      const out = await send<T>(path, opts);
      if (lose && opts.method === "POST" && path.endsWith("bill-payments")) {
        lose = false;
        throw new Error("connection lost");
      }
      return out;
    });
    const b = readBill(await r.list([BILLS]), "Electric");
    const next = { ...b, paymentHistory: [...(b.paymentHistory ?? []), { date: new Date(2027, 0, 5).getTime(), amount: 12.34 }] };
    await expect(saveBill(r, next)).rejects.toThrow("connection lost");
    await expect(saveBill(r, next)).rejects.toThrow(/reload/i);
    expect((await rows("bill-payments")).filter((p) => p.amount === "12.34")).toHaveLength(1);
    // After a reload, saving works again.
    await r.list([BILLS]);
    await saveBill(r, { ...readBill(await r.list([BILLS]), "Electric"), notes: "fine" });
  });

  it("a save the server refused outright can be put right without a reload", async () => {
    const { r } = tab();
    const b = readBill(await r.list([BILLS]), "Electric");
    await expect(saveBill(r, { ...b, dueDay: 99 })).rejects.toMatchObject({ status: 400 });
    await saveBill(r, { ...b, dueDay: 20 });
    expect((await rows("bills")).find((x) => x.name === "Electric")).toMatchObject({ due_day: 20 });
  });
});
