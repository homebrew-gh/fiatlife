/** Net worth and each account's balance by day (own server only, SCHEMA §2.17). */
import { useEffect, useState } from "react";
import { OWN_SERVER } from "./api";
import { send } from "./server/http";
import { householdPath } from "./server/session";

export type NetWorthDay = { date: number; total: number; assets: number; debt: number };
export type NetWorthHistory = {
  days: NetWorthDay[];
  /** One figure per day by account id; null before it was first saved. Dollars that day for a wallet. */
  accounts: Map<string, (number | null)[]>;
};

type Answer = {
  days: { date: string; total: string; assets: string; debt: string; bitcoin_sats?: number; bitcoin_usd?: string | null }[];
  accounts: { id: string; type?: string; values: (string | null)[] }[];
};

export function parseHistory(a: Answer): NetWorthHistory {
  // The day's price for one sat, as the server used it.
  const price = a.days.map((d) => (d.bitcoin_usd != null && d.bitcoin_sats ? Number(d.bitcoin_usd) / d.bitcoin_sats : null));
  return {
    days: a.days.map((d) => ({ date: new Date(`${d.date}T00:00`).getTime(), total: Number(d.total), assets: Number(d.assets), debt: Number(d.debt) })),
    accounts: new Map(
      a.accounts.map((x) => [
        x.id,
        x.values.map((v, i) => {
          if (v == null) return null;
          if (x.type !== "btc_wallet") return Number(v);
          return price[i] == null ? null : Number(v) * price[i]!;
        }),
      ]),
    ),
  };
}

/** `fresh` changes when balances do, so the last point keeps up. Null until it is known. */
export function useNetWorthHistory(days: number, person: string | null, fresh: unknown): NetWorthHistory | null {
  const [history, setHistory] = useState<NetWorthHistory | null>(null);
  useEffect(() => {
    if (!OWN_SERVER) return;
    let live = true;
    const owner = person ? `&owner=${encodeURIComponent(person)}` : "";
    send<Answer>(householdPath(`/net-worth/history?days=${days}${owner}`)).then(
      (a) => live && setHistory(parseHistory(a)),
      () => live && setHistory(null),
    );
    return () => {
      live = false;
    };
  }, [days, person, fresh]);
  return history;
}

/** How a figure changed over the last [back] days, or since the first day when that is later. */
export function changeOver(values: (number | null)[], back = 30): { amount: number; days: number } | null {
  const last = values.length - 1;
  const now = values[last];
  if (now == null) return null;
  for (let i = Math.max(0, last - back); i < last; i++) {
    const then = values[i];
    if (then != null) return { amount: now - then, days: last - i };
  }
  return null;
}
