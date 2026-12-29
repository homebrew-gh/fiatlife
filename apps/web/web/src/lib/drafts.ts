/** What agents have filled in and a person hasn't looked over yet. */
import { send } from "./server/http";
import type { Json } from "./server/map";
import { householdPath } from "./server/session";

export type DraftRow = { id: string; record_type: string; target_id: string | null; content: Json; drafted_by: string | null; note: string | null; created_utc: string; updated_utc: string };

/** The caller's own drafts of new records of a type, each with the name of the key that made it. */
export async function listDrafts(type: string): Promise<{ row: DraftRow; from: string | null }[]> {
  const { drafts } = await send<{ drafts: DraftRow[] }>(householdPath("/drafts"));
  const mine = drafts.filter((d) => d.record_type === type && d.target_id == null);
  if (mine.length === 0) return [];
  const { tokens } = await send<{ tokens: { id: string; label: string }[] }>("/auth/tokens");
  const names = new Map(tokens.map((t) => [t.id, t.label]));
  return mine.map((row) => {
    const token = /^agent:(.+)$/.exec(row.drafted_by ?? "")?.[1];
    return { row, from: token ? (names.get(token) ?? "An agent") : null };
  });
}

/** Save it as the person left the form, then add it. A refusal keeps it waiting, with their changes. */
export async function approveDraft(id: string, content: Json): Promise<void> {
  const path = householdPath(`/drafts/${id}`);
  await send(path, { method: "PUT", json: { content } });
  await send(`${path}/done`, { method: "POST", json: {} });
}

export const discardDraft = (id: string) => send<void>(householdPath(`/drafts/${id}`), { method: "DELETE" });
