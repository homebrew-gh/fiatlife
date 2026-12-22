import { ApiError } from "./apiError";

export type AppDataRecord = {
  event_id: string;
  d_tag?: string | null;
  ciphertext: string;
  plaintext?: string | null;
  decrypt_error?: string | null;
  tags?: string[][];
};

export type SimpleFinStatus = {
  connected: boolean;
  connected_at_ms?: number | null;
  last_fetched_at_ms?: number | null;
  create_token_url: string;
};

export type SimpleFinAccount = {
  /** `conn_id:account_id` — stored on linked FiatLife accounts. */
  key: string;
  name: string;
  institution: string;
  currency: string;
  balance: number | null;
  available_balance: number | null;
  balance_date_ms: number | null;
};

export type SimpleFinBalances = {
  fetched_at_ms: number;
  /** True when the server reused a fetch from the last hour. */
  cached: boolean;
  accounts: SimpleFinAccount[];
  messages: { code: string; message: string }[];
};

export type BtcPrice = {
  usd: number;
  fetched_at_ms: number;
  source: string;
  /** True when the latest fetch failed and an older price was returned. */
  stale: boolean;
};

export { ApiError };
export { api } from "./server/api";
