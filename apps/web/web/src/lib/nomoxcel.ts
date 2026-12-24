/**
 * Bitcoin wallets that follow a NoMoXcel wallet (SCHEMA §2.20). The server reads the totals with
 * the signed-in person's own key, and writes them on the wallet; this only says which follows which.
 */
import { ApiError } from "./apiError";
import type { PeerStatus } from "./cypherlog";
import { send } from "./server/http";
import { household, householdPath } from "./server/session";

export type NomoxcelWallet = {
  ref: string;
  name: string;
  sats: number;
  /** Everyone in the household sees all of it in NoMoXcel. */
  shared: boolean;
  /** The wallet here that follows it. */
  linkedTo: string | null;
};
type Raw = { status: PeerStatus; wallets: { ref: string; name: string; visibility: string; sats: number; shared_sats: number; linked_to: string | null }[] };

export async function listNomoxcel(): Promise<{ status: PeerStatus; wallets: NomoxcelWallet[] }> {
  const a = await send<Raw>(householdPath("/nomoxcel-wallets"));
  return {
    status: a.status,
    wallets: a.wallets.map((w) => ({ ref: w.ref, name: w.name, sats: w.sats, shared: w.visibility === "household" && w.shared_sats === w.sats, linkedTo: w.linked_to && household().records.shown(w.linked_to) })),
  };
}

/** Bitcoin NoMoXcel knows of that no wallet here counts. */
export const uncounted = (list: NomoxcelWallet[]) => list.filter((w) => !w.linkedTo && w.sats > 0);

/** `null`: the wallet keeps its amount, and is typed by hand again. */
export async function follow(walletId: string, ref: string | null): Promise<void> {
  const id = household().records.stored(walletId);
  if (!id) throw new ApiError(404, "Save the wallet first.");
  try {
    await send(householdPath(`/btc-wallets/${id}/nomoxcel`), { method: "PUT", json: { ref } });
  } catch (e) {
    if (!(e instanceof ApiError)) throw e;
    if (e.status === 409) throw new ApiError(409, "NoMoXcel isn't answering, so nothing changed. Try again in a moment.");
    if (e.status === 403) throw new ApiError(403, "Only the person who added this wallet can change where its amount comes from.");
    if (e.status === 400) throw new ApiError(400, "That can't be linked. It may be private in NoMoXcel while the wallet here is shared, or another wallet here already counts it.");
    throw e;
  }
}

/** A new wallet that follows it, seen by the household only where NoMoXcel shows it to them. */
export async function addFollowing(w: NomoxcelWallet): Promise<void> {
  const made = await send<{ id: string }>(householdPath("/btc-wallets"), { json: { name: w.name, sats: 0, visibility: w.shared ? "household" : "private" } });
  try {
    await follow(made.id, w.ref);
  } catch (e) {
    await send(householdPath(`/btc-wallets/${made.id}`), { method: "DELETE" }).catch(() => {});
    throw e;
  }
}

// ---- Connecting ----

export type NomoxcelConnection = { installed: boolean; status: PeerStatus; /** The id of the key pasted here, never the key. */ key: string | null };

export async function nomoxcelConnection(): Promise<NomoxcelConnection> {
  const [keys, asked] = await Promise.all([send<{ peers?: string[]; peer_tokens: { id: string; app: string }[] }>("/me/peer-tokens"), listNomoxcel()]);
  return { installed: keys.peers?.includes("nomoxcel") ?? false, status: asked.status, key: keys.peer_tokens.find((t) => t.app === "nomoxcel")?.id ?? null };
}

/** Keep the key made in NoMoXcel, unless NoMoXcel turns it down. */
export async function connectNomoxcel(key: string): Promise<PeerStatus> {
  const { id } = await send<{ id: string }>("/me/peer-tokens", { json: { app: "nomoxcel", token: key.trim() } });
  const { status } = await listNomoxcel();
  if (status === "refused") await disconnectNomoxcel(id);
  return status;
}
export const disconnectNomoxcel = (id: string) => send<void>(`/me/peer-tokens/${id}`, { method: "DELETE" });
