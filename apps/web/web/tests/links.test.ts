/** Payments linked to CypherLog, as the Spending screen uses them: a real FiatLife, a stand-in CypherLog. */
import { randomUUID } from "node:crypto";
import { createServer, type Server } from "node:http";
import { createRequire } from "node:module";
import type { AddressInfo } from "node:net";
import { join } from "node:path";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import * as log from "../src/lib/cypherlog";
import * as session from "../src/lib/server/session";
import * as tx from "../src/lib/transactions";
import { PASSWORD, startServer, type TestServer } from "./server";

const { DatabaseSync } = createRequire(import.meta.url)("node:sqlite") as typeof import("node:sqlite");

const ACME = `cypherlog:company:${randomUUID()}`;
const CLINIC = `cypherlog:company:${randomUUID()}`;
const DECK = `cypherlog:project:${randomUUID()}`;
const NAMES = [
  { ref: ACME, type: "company", name: "Acme Plumbing", detail: "Plumber", visibility: "household", url: "https://log.example/asset/company/1" },
  { ref: CLINIC, type: "company", name: "Clinic", detail: null, visibility: "private", url: null },
  { ref: DECK, type: "project", name: "Deck", detail: "in_progress", visibility: "household", url: null },
];

describe("links to CypherLog", () => {
  let server: TestServer;
  let other: Server;
  let down = false;
  beforeEach(async () => {
    down = false;
    other = createServer((req, res) => {
      const q = new URL(req.url!, "http://x").searchParams;
      const status = down ? 500 : req.headers.authorization === "Bearer sams" ? 200 : 401;
      const refs = q.get("refs")?.split(",");
      const targets = NAMES.filter((t) => (refs ? refs.includes(t.ref) : t.type === q.get("type") && t.name.toLowerCase().includes((q.get("q") ?? "").toLowerCase())));
      res.writeHead(status, { "Content-Type": "application/json" }).end(JSON.stringify(status === 200 ? { targets } : {}));
    });
    await new Promise<void>((done) => other.listen(0, "127.0.0.1", done));
    const at = `http://127.0.0.1:${(other.address() as AddressInfo).port}`;
    server = await startServer({ golden: false, env: { FIATLIFE_PEER_CYPHERLOG_URL: at, FIATLIFE_OUTBOUND_ALLOW: "127.0.0.1" } });
    vi.stubGlobal("fetch", server.browser());
    vi.stubGlobal("location", { origin: server.url });
    await session.signInWithPassword("sam", PASSWORD);
    session.openHousehold("home");
  });
  afterEach(() => {
    vi.unstubAllGlobals();
    server.stop();
    other.close();
  });

  const payments = async (visibility: string, amounts: string[]) => {
    const sam = await server.signIn();
    const account = await sam<{ id: string }>("/households/home/bank-accounts", { json: { name: "Checking", account_type: "CHECKING", balance: "100", visibility } });
    const db = new DatabaseSync(join(server.data, "fiatlife.db"));
    db.exec("PRAGMA busy_timeout = 5000");
    const add = db.prepare(
      `INSERT INTO bank_transactions (id, household_id, account_type, account_id, external_id, date, pending, amount, description, payee, memo, merchant, created_utc)
       SELECT ?, id, 'bank_account', ?, ?, '2026-03-02', 0, ?, 'ACME 12', 'Acme', '', 'acme', '2026-01-01T00:00:00.000Z' FROM households`,
    );
    const ids = amounts.map((a) => {
      const i = randomUUID();
      add.run(i, account.id, i, a);
      return i;
    });
    db.close();
    return ids;
  };

  it("connects, links by hand and by rule, and shows it all back", async () => {
    expect(await log.connection()).toEqual({ installed: true, status: "not_connected", theirKey: null, ourKeys: [] });
    expect(await log.connect("wrong")).toBe("refused");
    expect((await log.connection()).theirKey).toBeNull(); // a key that doesn't work isn't kept
    expect(await log.connect(" sams \n")).toBe("ok");
    const key = await log.makeKey();
    expect(key).toMatch(/\S{20,}/);
    const c = await log.connection();
    expect(c).toMatchObject({ installed: true, status: "ok", ourKeys: [{ label: "CypherLog" }] });

    const [a, b] = await payments("household", ["-10.00", "-20.00"]);
    const read = async (id: string) => (await tx.getTransaction(id))!;
    expect((await read(a!)).links).toEqual({ business: null, project: null });
    expect(await log.findTargets("project", "")).toEqual({ status: "ok", list: [{ ref: DECK, name: "Deck", detail: "in progress", shared: true }] });
    expect((await log.findTargets("company", "ACME")).list.map((t) => t.name)).toEqual(["Acme Plumbing"]);

    await log.setLink(a!, "project", DECK);
    await log.linkAlways(await read(a!), ACME);
    expect((await read(a!)).links).toEqual({ business: { ref: ACME, name: "Acme Plumbing", url: "https://log.example/asset/company/1", automatic: true }, project: { ref: DECK, name: "Deck", url: null, automatic: false } });
    expect((await read(b!)).links.business?.automatic).toBe(true);
    await log.setLink(b!, "business", null);
    const rules = await log.listLinkRules();
    expect(rules).toMatchObject([{ merchant: "acme", name: "Acme Plumbing", count: 1 }]);
    await log.deleteLinkRule(rules[0]!.id);
    expect((await read(a!)).links.business).toBeNull();

    // A private business on a shared account is refused in words a person can act on.
    await expect(log.setLink(a!, "business", CLINIC)).rejects.toThrow(/private in CypherLog/);
    const [own] = await payments("private", ["-30.00"]);
    await log.setLink(own!, "business", CLINIC);

    down = true;
    expect((await read(a!)).links.project).toEqual({ ref: DECK, name: null, url: null, automatic: false });
    await expect(log.setLink(b!, "business", ACME)).rejects.toThrow(/CypherLog isn't answering/);
    expect((await log.connection()).status).toBe("unavailable");
    await log.disconnect((await log.connection()).theirKey!);
    expect((await log.connection()).status).toBe("not_connected");
    await log.removeKey((await log.connection()).ourKeys[0]!.id);
    expect((await log.connection()).ourKeys).toEqual([]);
    expect(await tx.getTransaction(randomUUID())).toBeNull();
  });

  it("offers links where they can go", () => {
    const base = { category: null, links: { business: null, project: null } };
    const t = (over: Partial<tx.Txn>) => ({ ...base, ...over }) as tx.Txn;
    expect(log.canLink(t({}))).toBe(true);
    expect(log.canLink(t({ category: tx.HIDDEN }))).toBe(true);
    expect(log.canLink(t({ category: tx.TRANSFER }))).toBe(false);
    expect(log.canLink(t({ category: tx.INCOME }))).toBe(false);
  });
});
