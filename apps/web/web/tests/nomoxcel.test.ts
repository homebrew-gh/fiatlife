/** Wallets that follow NoMoXcel's, as the Accounts screen uses them: a real FiatLife, a stand-in NoMoXcel. */
import { randomUUID } from "node:crypto";
import { createServer, type Server } from "node:http";
import type { AddressInfo } from "node:net";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { parseBitcoinWalletRecord, serializeBitcoinWallet, walletDetail, type BitcoinWallet } from "../src/lib/bitcoin";
import * as nx from "../src/lib/nomoxcel";
import { api } from "../src/lib/server/api";
import * as session from "../src/lib/server/session";
import { PASSWORD, startServer, type TestServer } from "./server";

const COLD = `nomoxcel:wallet:${randomUUID()}`;
const IRA = `nomoxcel:wallet:${randomUUID()}`;
const wallet = (ref: string, name: string, visibility: string, held_sats: number, shared_sats: number) => ({ ref, name, visibility, archived: false, held_sats, shared_sats, url: "https://coins.example/app/home" });

let server: TestServer;
let other: Server;
let down = false;
beforeEach(async () => {
  down = false;
  other = createServer((req, res) => {
    const status = down ? 500 : req.headers.authorization === "Bearer sams" ? 200 : 401;
    const wallets = [wallet(COLD, "Cold", "household", 5_000_000, 5_000_000), wallet(IRA, "IRA", "private", 900_000, 0), wallet(`nomoxcel:wallet:${randomUUID()}`, "Empty", "household", 0, 0)];
    res.writeHead(status, { "Content-Type": "application/json" }).end(JSON.stringify(status === 200 ? { wallets } : {}));
  });
  await new Promise<void>((done) => other.listen(0, "127.0.0.1", done));
  const at = `http://127.0.0.1:${(other.address() as AddressInfo).port}`;
  server = await startServer({ golden: false, env: { FIATLIFE_PEER_NOMOXCEL_URL: at, FIATLIFE_OUTBOUND_ALLOW: "127.0.0.1" } });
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

const wallets = async () => (await api.listAppData(["fiatlife/btc/"])).map((r) => parseBitcoinWalletRecord(r.d_tag!, r.plaintext!)!).sort((a, b) => a.name.localeCompare(b.name));
const save = (w: BitcoinWallet) => api.publishAppData({ d_tag: `fiatlife/btc/${w.id}`, plaintext: serializeBitcoinWallet(w) });
const left = async () => nx.uncounted((await nx.listNomoxcel()).wallets).map((w) => w.name);

it("connects, counts each NoMoXcel wallet once, and keeps the last amount when it's away", async () => {
  expect(await nx.nomoxcelConnection()).toEqual({ installed: true, status: "not_connected", key: null });
  expect(await nx.connectNomoxcel("wrong")).toBe("refused");
  expect((await nx.nomoxcelConnection()).key).toBeNull(); // a key that doesn't work isn't kept
  expect(await nx.connectNomoxcel(" sams \n")).toBe("ok");
  expect(await left()).toEqual(["Cold", "IRA"]); // an empty one is nothing to miss

  // One typed by hand so far takes its amount from there.
  await wallets();
  await save({ id: "mine", name: "Mine", sats: 7, createdAt: 1, updatedAt: 1 });
  await nx.follow("mine", COLD);
  let [mine] = await wallets();
  expect(mine).toMatchObject({ id: "mine", sats: 5_000_000, nomoxcelRef: COLD });
  expect(walletDetail(mine!)).toMatch(/^0\.05 BTC · From NoMoXcel, \w+ \d+/);
  // Its name is still the person's to change.
  await save({ ...mine!, name: "Our coins" });
  [mine] = await wallets();
  expect(mine).toMatchObject({ name: "Our coins", sats: 5_000_000, nomoxcelRef: COLD });
  await expect(nx.follow("mine", IRA)).rejects.toThrow(/private in NoMoXcel/);

  // The other becomes a new wallet, private as it is there.
  await nx.addFollowing((await nx.listNomoxcel()).wallets.find((w) => w.ref === IRA)!);
  expect((await wallets()).map((w) => [w.name, w.sats])).toEqual([["IRA", 900_000], ["Our coins", 5_000_000]]);
  expect(await left()).toEqual([]);

  down = true;
  expect((await wallets()).map((w) => w.sats)).toEqual([900_000, 5_000_000]);
  await expect(nx.follow("mine", COLD)).rejects.toThrow(/isn't answering/);
  await nx.follow("mine", null);
  expect((await wallets())[1]).toMatchObject({ sats: 5_000_000, nomoxcelRef: null });
  await nx.disconnectNomoxcel((await nx.nomoxcelConnection()).key!);
  expect((await nx.nomoxcelConnection()).status).toBe("not_connected");
});
