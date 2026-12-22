/**
 * Payments linked to CypherLog's businesses and projects (SCHEMA §2.19). FiatLife keeps the links;
 * the names come from CypherLog through the server, with the signed-in person's own key.
 */
import { ApiError } from "./apiError";
import { send } from "./server/http";
import { householdPath } from "./server/session";
import { INCOME, TRANSFER, type Txn } from "./transactions";

export type Role = "business" | "project";
export type Kind = "company" | "project";
/** Why there is nothing to show, or `ok`. */
export type PeerStatus = "ok" | "not_connected" | "refused" | "unavailable";
export type Target = { ref: string; name: string; detail: string | null; shared: boolean };
export type OurKey = { id: string; label: string; lastUsed: string | null };
export type Connection = {
  /** Whether the server knows where CypherLog is. */
  installed: boolean;
  status: PeerStatus;
  /** The id of the key pasted here, never the key. */
  theirKey: string | null;
  /** Keys made here for CypherLog to use. */
  ourKeys: OurKey[];
};

export const KIND: Record<Role, Kind> = { business: "company", project: "project" };

/** Money moving between accounts, or coming in, isn't a payment to anyone. */
export const canLink = (t: Txn) => t.category !== TRANSFER && t.category !== INCOME;

type RawTargets = { status: PeerStatus; targets: { ref: string; name: string; detail: string | null; visibility: string }[] };

export async function findTargets(kind: Kind, text: string): Promise<{ status: PeerStatus; list: Target[] }> {
  const a = await send<RawTargets>(`/linked-targets?${new URLSearchParams({ type: kind, q: text.trim() })}`);
  return { status: a.status, list: a.targets.map((t) => ({ ref: t.ref, name: t.name, detail: t.detail?.replace(/_/g, " ") ?? null, shared: t.visibility === "household" })) };
}

/** What went wrong in words that fit linking. */
async function explained<T>(work: Promise<T>): Promise<T> {
  try {
    return await work;
  } catch (e) {
    if (e instanceof ApiError && e.status === 409) throw new ApiError(409, "CypherLog isn't answering, so nothing was linked. Try again in a moment.");
    if (e instanceof ApiError && e.status === 400) throw new ApiError(400, "That can't be linked to this payment. It may be private in CypherLog while this account is shared, or it was removed there.");
    throw e;
  }
}

/** `null` takes the link off, and keeps a rule from putting one back. */
export const setLink = (id: string, role: Role, ref: string | null) => explained(send<unknown>(householdPath(`/transactions/${id}/links/${role}`), { method: "PUT", json: { ref } }));

/** This payment and every other to the same merchant, past and future. */
export const linkAlways = (t: Txn, ref: string) => explained(send<unknown>(householdPath("/link-rules"), { json: { merchant: t.merchant, ref, transaction_id: t.id } }));

export type LinkRule = { id: string; merchant: string; ref: string; name: string | null; count: number };
export const listLinkRules = async () => (await send<{ rules: LinkRule[] }>(householdPath("/link-rules"))).rules;
export const deleteLinkRule = (id: string) => send<void>(householdPath(`/link-rules/${id}`), { method: "DELETE" });

// ---- Connecting ----

type Token = { id: string; kind: string; label: string; scopes: string[]; last_used_utc: string | null };

export async function connection(): Promise<Connection> {
  const [theirs, ours, asked] = await Promise.all([
    send<{ peers?: string[]; peer_tokens: { id: string; app: string }[] }>("/me/peer-tokens"),
    send<{ tokens: Token[] }>("/auth/tokens"),
    findTargets("project", ""),
  ]);
  return {
    installed: theirs.peers?.includes("cypherlog") ?? false,
    status: asked.status,
    theirKey: theirs.peer_tokens.find((t) => t.app === "cypherlog")?.id ?? null,
    ourKeys: ours.tokens.filter((t) => t.kind === "peer_app" && t.scopes.includes("peer")).map((t) => ({ id: t.id, label: t.label, lastUsed: t.last_used_utc })),
  };
}

/** Whether this person has connected CypherLog. It may still not answer. */
export const isConnected = async () => (await send<{ peer_tokens: { app: string }[] }>("/me/peer-tokens")).peer_tokens.some((t) => t.app === "cypherlog");

/** Keep the key made in CypherLog, unless CypherLog turns it down. */
export async function connect(key: string): Promise<PeerStatus> {
  const { id } = await send<{ id: string }>("/me/peer-tokens", { json: { app: "cypherlog", token: key.trim() } });
  const { status } = await findTargets("project", "");
  if (status === "refused") await disconnect(id);
  return status;
}
export const disconnect = (id: string) => send<void>(`/me/peer-tokens/${id}`, { method: "DELETE" });

/** A key for CypherLog. It reads payments linked to a business or project, and nothing else. */
export const makeKey = async () =>
  (await send<{ token: string }>("/auth/tokens", { json: { kind: "peer_app", label: "CypherLog", scopes: ["peer"], households: ["*"], allowed_visibilities: ["household", "private"] } })).token;
export const removeKey = (id: string) => send<void>(`/auth/tokens/${id}`, { method: "DELETE" });
