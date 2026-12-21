import { ApiError } from "./apiError";
import { serverApi } from "./server/api";

export type AuthStatus = {
  has_state: boolean;
  unlocked: boolean;
  npub?: string | null;
  relay_url?: string | null;
  relay_urls?: string[];
  detected_relay_url?: string | null;
  detected_relay_label?: string | null;
  /** LAN wss:// URL from linked nostr-rs-relay, when available. */
  suggested_relay_url?: string | null;
  /** Best URL to pre-fill on setup (suggested, else internal detected). */
  relay_prefill_url?: string | null;
};

export type AppDataRecord = {
  event_id: string;
  d_tag?: string | null;
  ciphertext: string;
  plaintext?: string | null;
  decrypt_error?: string | null;
  tags?: string[][];
};

export type OutboxFailedItem = {
  id: number;
  label: string;
  error: string;
};

/** Background relay-publish queue state (drives the "not synced" badge). */
export type OutboxStatus = {
  pending: number;
  failed: number;
  failed_items: OutboxFailedItem[];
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

export type SetupBody = {
  nsec: string;
  passphrase: string;
  relay_url?: string;
};

export type UnlockBody = {
  passphrase: string;
};

export type WipeBody = {
  passphrase: string;
  confirmation: string;
};

export type RelaySettingsInput = {
  relay_url?: string;
  relay_urls?: string[];
};

export { ApiError };

let unauthorizedHandler: (() => void) | null = null;

export function setUnauthorizedHandler(handler: (() => void) | null) {
  unauthorizedHandler = handler;
}

async function request<T>(
  path: string,
  init?: RequestInit & { json?: unknown },
): Promise<T> {
  const headers = new Headers(init?.headers);
  let body: BodyInit | undefined = init?.body ?? undefined;
  if (init?.json !== undefined) {
    headers.set("Content-Type", "application/json");
    body = JSON.stringify(init.json);
  }
  headers.set("Accept", "application/json");
  const res = await fetch(path, {
    ...init,
    headers,
    body,
    credentials: "same-origin",
  });
  const text = await res.text();
  let parsed: unknown = undefined;
  if (text.length > 0) {
    try {
      parsed = JSON.parse(text);
    } catch {
      parsed = { error: text };
    }
  }
  if (!res.ok) {
    const msg =
      (parsed as { error?: string } | undefined)?.error ??
      `${res.status} ${res.statusText}`;
    if (res.status === 401 && unauthorizedHandler) {
      unauthorizedHandler();
    }
    throw new ApiError(res.status, msg);
  }
  return parsed as T;
}

const relayApi = {
  health: () => request<{ ok: boolean }>("/api/health"),
  authStatus: () => request<AuthStatus>("/api/auth/status"),
  authSetup: (body: SetupBody) =>
    request<AuthStatus>("/api/auth/setup", { method: "POST", json: body }),
  authUnlock: (body: UnlockBody) =>
    request<AuthStatus>("/api/auth/unlock", { method: "POST", json: body }),
  authLock: () =>
    request<{ ok: boolean }>("/api/auth/lock", { method: "POST" }),
  authWipe: (body: WipeBody) =>
    request<{ ok: boolean }>("/api/auth/wipe", { method: "POST", json: body }),
  getRelay: () =>
    request<{ relay_url: string; relay_urls: string[] }>("/api/settings/relay"),
  setRelay: (body: RelaySettingsInput) =>
    request<{ relay_url: string; relay_urls: string[] }>("/api/settings/relay", {
      method: "PUT",
      json: body,
    }),
  /** `prefixes`: the addresses the caller wants. The relay build answers with everything. */
  listAppData: (_prefixes: string[]) => request<AppDataRecord[]>("/api/nostr/app-data"),
  relayConnection: () =>
    request<{ connected: boolean; message?: string | null }>(
      "/api/nostr/connection",
    ),
  /** `since` is only for FiatLife's own server: the copy these edits started from. */
  publishAppData: ({ since: _own, ...body }: { d_tag: string; plaintext: string; since?: string }) =>
    request<{ event_id: string }>("/api/nostr/app-data", {
      method: "POST",
      json: body,
    }),
  listCypherLogSubscriptions: () =>
    request<
      Array<{
        event_id: string;
        d_tag: string;
        created_at: number;
        tags: string[][];
        content: string;
        plaintext?: string | null;
        decrypt_error?: string | null;
      }>
    >("/api/nostr/cypherlog/subscriptions"),
  publishCypherLogSubscription: (body: { tags: string[][] }) =>
    request<{ event_id: string }>("/api/nostr/cypherlog/subscription", {
      method: "POST",
      json: body,
    }),
  publishNostrDeletion: (body: { kind: number; d_tag: string }) =>
    request<{ event_id: string }>("/api/nostr/deletion", {
      method: "POST",
      json: body,
    }),
  outboxStatus: () => request<OutboxStatus>("/api/nostr/outbox"),
  outboxRetry: () =>
    request<OutboxStatus>("/api/nostr/outbox/retry", { method: "POST" }),
  outboxClear: () =>
    request<OutboxStatus>("/api/nostr/outbox/clear", { method: "POST" }),
  blossomStatus: () =>
    request<{ configured: boolean; url: string | null }>("/api/blossom/status"),
  btcPrice: () => request<BtcPrice>("/api/btc/price"),
  simplefinStatus: () => request<SimpleFinStatus>("/api/simplefin/status"),
  simplefinConnect: (token: string) =>
    request<SimpleFinBalances>("/api/simplefin/connect", {
      method: "POST",
      json: { token },
    }),
  simplefinSync: () =>
    request<SimpleFinBalances>("/api/simplefin/sync", { method: "POST" }),
  /** Last saved fetch; never contacts SimpleFIN. */
  simplefinBalances: () =>
    request<SimpleFinBalances | null>("/api/simplefin/balances"),
  simplefinDisconnect: () =>
    request<{ ok: boolean }>("/api/simplefin/disconnect", { method: "POST" }),
  blossomUpload: async (file: File) => {
    const form = new FormData();
    form.append("file", file);
    const res = await fetch("/api/blossom/upload", {
      method: "POST",
      body: form,
      credentials: "same-origin",
    });
    const text = await res.text();
    let parsed: unknown = undefined;
    if (text.length > 0) {
      try {
        parsed = JSON.parse(text);
      } catch {
        parsed = { error: text };
      }
    }
    if (!res.ok) {
      const msg =
        (parsed as { error?: string } | undefined)?.error ??
        `${res.status} ${res.statusText}`;
      if (res.status === 401 && unauthorizedHandler) unauthorizedHandler();
      throw new ApiError(res.status, msg);
    }
    return parsed as {
      url: string;
      sha256: string;
      size: number;
      type: string;
      uploaded: number;
    };
  },
  blossomDownload: async (sha256: string) => {
    const res = await fetch(`/api/blossom/${encodeURIComponent(sha256)}`, {
      credentials: "same-origin",
    });
    if (!res.ok) {
      const text = await res.text();
      let msg = `${res.status} ${res.statusText}`;
      try {
        const parsed = JSON.parse(text) as { error?: string };
        if (parsed.error) msg = parsed.error;
      } catch {
        if (text) msg = text;
      }
      if (res.status === 401 && unauthorizedHandler) unauthorizedHandler();
      throw new ApiError(res.status, msg);
    }
    return res.blob();
  },
  /**
   * "Export everything" zip (see docs/EXPORT_FORMAT.md). Holds plaintext
   * financial data: hand it straight to the user as a download.
   */
  exportEverything: async (includeSecrets: boolean) => {
    const res = await fetch("/api/export", {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ include_secrets: includeSecrets }),
      credentials: "same-origin",
      cache: "no-store",
    });
    if (!res.ok) {
      const text = await res.text();
      let msg = `${res.status} ${res.statusText}`;
      try {
        const parsed = JSON.parse(text) as { error?: string };
        if (parsed.error) msg = parsed.error;
      } catch {
        if (text) msg = text;
      }
      if (res.status === 401 && unauthorizedHandler) unauthorizedHandler();
      throw new ApiError(res.status, msg);
    }
    const disposition = res.headers.get("Content-Disposition") ?? "";
    const fileName =
      /filename="([^"]+)"/.exec(disposition)?.[1] ?? "fiatlife-export.zip";
    return { fileName, buffer: await res.arrayBuffer() };
  },
};

export type Api = typeof relayApi;

/**
 * Which backend this build talks to: FiatLife's own server (`npm run build:server`), or the relay
 * backend in `apps/web/server` (the default, until the switch-over).
 */
export const OWN_SERVER = import.meta.env.VITE_BACKEND === "server";

/** The relay build's other calls, switched off: a leftover use fails out loud. */
const switchedOff = Object.fromEntries(
  Object.keys(relayApi).map((name) => [
    name,
    async () => {
      throw new ApiError(0, `${name} isn't part of this version.`);
    },
  ]),
) as unknown as Api;

export const api: Api = OWN_SERVER ? { ...switchedOff, ...serverApi } : relayApi;
