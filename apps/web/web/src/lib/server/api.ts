/** What the screens ask for, answered by FiatLife's own server. The rest of `Api` is relay-only. */
import type { Api, BtcPrice, SimpleFinAccount, SimpleFinBalances, SimpleFinStatus } from "../api";
import { ApiError } from "../apiError";
import { send, sendForBlob } from "./http";
import { household, householdPath } from "./session";

const HOUR = 3_600_000;
const CREATE_TOKEN = "https://bridge.simplefin.org/simplefin/create";

type Connection = {
  connected: boolean;
  connected_utc?: string | null;
  last_fetched_utc?: string | null;
  last_result?: string | null;
  queued?: boolean;
  accounts: { account_key: string; name: string; institution: string | null; balance: string | null; available_balance: string | null; balance_as_of_utc: string | null }[];
};

const at = (v?: string | null) => (v ? Date.parse(v) : null);
const num = (v: string | null) => (v == null ? null : Number(v));

function balances(c: Connection, cached: boolean): SimpleFinBalances {
  return {
    fetched_at_ms: at(c.last_fetched_utc) ?? 0,
    cached,
    accounts: c.accounts.map(
      (a): SimpleFinAccount => ({
        key: a.account_key,
        name: a.name,
        institution: a.institution ?? "",
        currency: "USD",
        balance: num(a.balance),
        available_balance: num(a.available_balance),
        balance_date_ms: at(a.balance_as_of_utc),
      }),
    ),
    messages: [],
  };
}

const connection = () => send<Connection>(householdPath("/simplefin"));

/** The server fetches in the background; wait for the answer to land. */
async function settled(before: Connection): Promise<SimpleFinBalances> {
  for (let i = 0; i < 40; i++) {
    await new Promise((r) => setTimeout(r, i < 5 ? 500 : 1500));
    const c = await connection();
    if (c.last_fetched_utc && c.last_fetched_utc !== before.last_fetched_utc && c.last_result === "ok") return balances(c, false);
    if (c.last_result === "needs_reentry") throw new ApiError(400, "SimpleFIN needs to be connected again.");
    if (c.last_result === "failed" && before.last_result !== "failed") break;
  }
  throw new ApiError(502, "SimpleFIN didn't answer. Your balances are as they were; the server tries again every 6 hours.");
}

export const serverApi: Pick<
  Api,
  | "listAppData"
  | "publishAppData"
  | "listCypherLogSubscriptions"
  | "outboxStatus"
  | "blossomStatus"
  | "blossomUpload"
  | "blossomDownload"
  | "btcPrice"
  | "simplefinStatus"
  | "simplefinConnect"
  | "simplefinSync"
  | "simplefinBalances"
  | "simplefinDisconnect"
> = {
  listAppData: (prefixes) => household().records.list(prefixes),
  publishAppData: async ({ d_tag, plaintext, since }) => {
    await household().records.save(d_tag, plaintext, since);
    return { event_id: "" };
  },
  // Imported subscriptions are ordinary bills here (SCHEMA §8.7).
  listCypherLogSubscriptions: async () => [],
  // A save is finished when it returns: nothing waits in a queue.
  outboxStatus: async () => ({ pending: 0, failed: 0, failed_items: [] }),
  blossomStatus: async () => ({ configured: true, url: null }),
  blossomUpload: async (file) => {
    const f = await send<{ sha256: string; bytes: number; mime: string }>(householdPath("/files"), { raw: file });
    return { url: "", sha256: f.sha256, size: f.bytes, type: f.mime, uploaded: Math.floor(Date.now() / 1000) };
  },
  blossomDownload: async (sha256) => {
    const path = household().records.filePath(sha256);
    if (!path) throw new ApiError(404, "This file wasn't in the import, or its record isn't saved yet.");
    return sendForBlob(path);
  },
  btcPrice: async (): Promise<BtcPrice> => {
    const p = await send<{ usd: string; as_of_utc: string; source: string }>("/btc/price").catch((e) => {
      throw e instanceof ApiError && e.status === 404 ? new ApiError(404, "The server has no BTC price yet. It asks once an hour.") : e;
    });
    const fetched_at_ms = Date.parse(p.as_of_utc);
    return { usd: Number(p.usd), fetched_at_ms, source: p.source, stale: Date.now() - fetched_at_ms > 2 * HOUR };
  },
  simplefinStatus: async (): Promise<SimpleFinStatus> => {
    const c = await connection();
    return { connected: c.connected, connected_at_ms: at(c.connected_utc), last_fetched_at_ms: at(c.last_fetched_utc), create_token_url: CREATE_TOKEN };
  },
  simplefinBalances: async () => {
    const c = await connection();
    return c.last_fetched_utc ? balances(c, true) : null;
  },
  simplefinDisconnect: async () => {
    await send(householdPath("/simplefin"), { method: "DELETE" });
    return { ok: true };
  },
  simplefinConnect: async (token) => {
    const c = await send<Connection>(householdPath("/simplefin/connect"), { json: { setup_token: token } });
    return settled(c);
  },
  simplefinSync: async () => {
    const before = await connection();
    const c = await send<Connection>(householdPath("/simplefin/sync"), { method: "POST", json: {} });
    return c.queued ? settled(before) : balances(c, true);
  },
};
