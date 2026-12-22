/** What the screens ask FiatLife's server for. */
import type { BtcPrice, SimpleFinAccount, SimpleFinBalances, SimpleFinStatus } from "../api";
import { ApiError } from "../apiError";
import { send } from "./http";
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

export const api = {
  /** `prefixes`: the addresses the caller wants. */
  listAppData: (prefixes: string[]) => household().records.list(prefixes),
  /** `since`: the copy these edits started from. */
  publishAppData: async ({ d_tag, plaintext, since }: { d_tag: string; plaintext: string; since?: string }) => {
    await household().records.save(d_tag, plaintext, since);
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
  simplefinBalances: async (): Promise<SimpleFinBalances | null> => {
    const c = await connection();
    return c.last_fetched_utc ? balances(c, true) : null;
  },
  simplefinDisconnect: async () => {
    await send(householdPath("/simplefin"), { method: "DELETE" });
    return { ok: true };
  },
  simplefinConnect: async (token: string) => {
    const c = await send<Connection>(householdPath("/simplefin/connect"), { json: { setup_token: token } });
    return settled(c);
  },
  simplefinSync: async () => {
    const before = await connection();
    const c = await send<Connection>(householdPath("/simplefin/sync"), { method: "POST", json: {} });
    return c.queued ? settled(before) : balances(c, true);
  },
};
