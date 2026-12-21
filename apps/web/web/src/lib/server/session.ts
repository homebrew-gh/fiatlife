/** Who is signed in, which household they are in, and that household's records. */
import { ApiError } from "../apiError";
import { send } from "./http";
import { Records } from "./records";
import type { Signer } from "./signers";

export type Profile = { id: string; username: string; display_name: string; has_password: boolean; role: string };
export type Household = { slug: string; title: string; role: "owner" | "contributor" | "reader" };

let current: { slug: string; records: Records } | null = null;

export function openHousehold(slug: string | null) {
  if (current?.slug !== slug) current = slug ? { slug, records: new Records(slug, undefined, globalThis.sessionStorage) } : null;
}

export function household(): { slug: string; records: Records } {
  if (!current) throw new Error("no household is open");
  return current;
}

export const householdPath = (rest: string) => `/households/${encodeURIComponent(household().slug)}${rest}`;

export const profile = () => send<Profile>("/me/profile");
export const households = async () => (await send<{ households: Household[] }>("/households")).households;
export const createHousehold = (slug: string, title: string) => send<Household>("/households", { json: { slug, title } });

/** A sign-in failure in words. `rejected` says what a 401 means here. */
async function explained<T>(work: Promise<T>, rejected: string): Promise<T> {
  try {
    return await work;
  } catch (e) {
    if (!(e instanceof ApiError)) throw e;
    const says: Record<number, string> = {
      401: rejected,
      404: "This invitation has ended or was already used. Ask for a new one.",
      409: "That username is taken.",
      429: "Too many tries. Wait a minute, then try again.",
    };
    throw new ApiError(e.status, says[e.status] ?? e.message);
  }
}

/**
 * Sign in with a Nostr key: the signer signs a one-minute challenge from the server. `ticket` is
 * set for an invited key with no account yet; `acceptInvitation` finishes with it.
 */
export async function signInWithNostr(signer: Signer): Promise<{ ticket: string | null }> {
  const { challenge } = await send<{ challenge: string }>("/auth/nostr/challenge", { json: { purpose: "sign_in" } });
  const event = await signer.signEvent({
    kind: 27235,
    created_at: Math.floor(Date.now() / 1000),
    tags: [
      ["u", `${location.origin}/api/v1/auth/nostr/verify`],
      ["method", "POST"],
      ["challenge", challenge],
    ],
    content: "",
  });
  const verify = send<{ signup_ticket?: string }>("/auth/nostr/verify", { json: { event, remember_device: true } });
  const answer = await explained(verify, "The server didn't accept that signature. Check this device's clock, then try again.").catch((e) => {
    if (e instanceof ApiError && e.status === 403) {
      throw new ApiError(403, "This key has no account here. Sign in with the key your account was made for, or ask for an invitation.");
    }
    throw e;
  });
  return { ticket: answer.signup_ticket ?? null };
}

export async function signInWithPassword(username: string, password: string): Promise<void> {
  await explained(
    send("/auth/login", { json: { username: username.trim().toLowerCase(), password, remember_device: true } }),
    "That username or password is not right.",
  );
}

export const signOut = () => send<void>("/auth/logout", { method: "POST", json: {} });

/** Join with an invitation link's token and a password, or with the ticket an invited key got. */
export async function acceptInvitation(input: { token?: string; ticket?: string; username: string; displayName: string; password?: string }): Promise<void> {
  const username = input.username.trim().toLowerCase();
  await explained(
    send("/invitations/accept", {
      json: {
        ...(input.token ? { token: input.token } : { signup_ticket: input.ticket }),
        username,
        display_name: input.displayName.trim() || username,
        ...(input.password ? { password: input.password } : {}),
        remember_device: true,
      },
    }),
    "This invitation has ended or was already used. Ask for a new one.",
  );
}

/** Set a new password from the one-time link `fiatlife reclaim` prints. */
export const resetPassword = (token: string, password: string) =>
  explained(send("/auth/password-reset/confirm", { json: { token, new_password: password } }), "This link has ended or was already used.");

export type Member = { user_id: string; username: string; display_name: string; role: Household["role"] };
export type Invitation = { id: string; role: string; email: string | null; nostr_pubkey: string | null; expires_utc: string };

export const members = async () => (await send<{ members: Member[] }>(householdPath("/members"))).members;
export const invitations = async () => (await send<{ invitations: Invitation[] }>(householdPath("/invitations"))).invitations;
/** By email address (the answer has the link to pass on) or by Nostr key (they just sign in). */
export const invite = (who: { email?: string; npub?: string }) =>
  send<{ id: string; link: string | null }>(householdPath("/invitations"), { json: { ...who, role: "contributor" } });
export const revokeInvitation = (id: string) => send<void>(householdPath(`/invitations/${id}`), { method: "DELETE" });

/** Share, or stop sharing, the caller's own records of these types. */
export const shareAll = (types: string[], visibility: "household" | "private") =>
  send<{ changed: number }>(householdPath("/share"), { json: { types, visibility } });

export type ImportReport = {
  status: string;
  dry_run: boolean;
  types: Record<string, { in_export: Record<string, number>; outcomes: Record<string, number> }>;
  rows: Record<string, number>;
  expected_in_app: Record<string, number>;
  files: { referenced: number; stored: number; missing: number };
  simplefin: string;
  needs_look: Record<string, { d_tag?: string; field?: string }[]>;
};
export const importZip = (zip: Blob, dryRun: boolean) =>
  send<ImportReport>(householdPath(`/import/export-zip?dry_run=${dryRun}`), { raw: zip });
