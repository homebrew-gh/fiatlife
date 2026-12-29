/**
 * What a bill came to each time, from its statements (SCHEMA §2.22). An agent fills one in and a
 * person adds it; the server then puts the bill on the newest one's amount and due date.
 */
import { ApiError } from "./apiError";
import type { Bill } from "./bill";
import { isCreditOrLoan } from "./bill";
import type { BillSubcategory } from "./billSubcategory";
import { approveDraft, listDrafts } from "./drafts";
import { send, sendForBlob } from "./server/http";
import { toMoney, type FileRow, type Json } from "./server/map";
import { household, householdPath } from "./server/session";

/** Dates are YYYY-MM-DD, as date fields hold them; "" is none. */
export type StatementForm = { amount: number; dueDate: string; periodStart: string; periodEnd: string; note: string };

export type StatementDraft = {
  id: string;
  form: StatementForm;
  /** The bill the agent says it is, by the id the screens use. */
  billId: string | null;
  biller: string;
  kind: BillSubcategory | null;
  from: string | null;
  message: string | null;
  file: { sha256: string; name: string } | null;
};

export type BillStatement = StatementForm & { id: string; file: { id: string; name: string } | null };

const str = (v: unknown) => (typeof v === "string" ? v : "");
const form = (c: Json): StatementForm => ({ amount: Number(c.amount) || 0, dueDate: str(c.due_date), periodStart: str(c.period_start), periodEnd: str(c.period_end), note: str(c.note) });

/** The caller's own, soonest due first. */
export async function listStatementDrafts(): Promise<StatementDraft[]> {
  return (await listDrafts("bill_statement"))
    .map(({ row, from }) => {
      const c = row.content;
      const file = (Array.isArray(c.files) ? (c.files as Json[]) : []).find((f) => f?.role === "statement");
      return {
        id: row.id,
        form: form(c),
        billId: str(c.bill_id) ? household().records.shown(str(c.bill_id)) : null,
        biller: str(c.biller),
        kind: (str(c.kind) || null) as BillSubcategory | null,
        from,
        message: row.note,
        file: file ? { sha256: str(file.sha256), name: str(file.name) || "Statement" } : null,
      };
    })
    .sort((a, b) => (a.form.dueDate < b.form.dueDate ? -1 : 1));
}

/** Bills that can have statements: not a card's or loan's payment. */
export const takesStatements = (bill: Bill) => !bill.isCancelled && !isCreditOrLoan(bill);

/** The bill a statement is most likely for: the one the agent named, else the only one its biller fits. */
export function likelyBill(draft: StatementDraft, bills: Bill[]): string | null {
  if (draft.billId) return bills.some((b) => b.id === draft.billId) ? draft.billId : null;
  const plain = (s?: string) => (s ?? "").toLowerCase().replace(/[^a-z0-9]+/g, " ").trim();
  const from = plain(draft.biller);
  if (!from) return null;
  const fits = bills.filter((b) => [plain(b.name), plain(b.billerName)].some((n) => n.length > 2 && (` ${from} `.includes(` ${n} `) || ` ${n} `.includes(` ${from} `))));
  return fits.length === 1 ? fits[0]!.id : null;
}

/** Add it to a bill, as the person left the form. */
export async function addStatement(draft: StatementDraft, billId: string, f: StatementForm): Promise<void> {
  const bill = household().records.stored(billId);
  if (!bill) throw new ApiError(404, "That bill isn't saved yet.");
  try {
    await approveDraft(draft.id, {
      bill_id: bill,
      amount: toMoney(f.amount),
      due_date: f.dueDate,
      period_start: f.periodStart || null,
      period_end: f.periodEnd || null,
      note: f.note.trim() || null,
      files: draft.file ? [{ role: "statement", sha256: draft.file.sha256, name: draft.file.name }] : [],
    });
  } catch (e) {
    if (e instanceof ApiError && e.status === 400) {
      if (e.message.includes("already has a statement")) throw new ApiError(400, "This bill already has a statement due that day. Change the date, or discard this one.");
      if (e.message.includes("covered_amount")) throw new ApiError(400, "Someone else pays more of this bill than it came to. Change that on the bill first.");
      if (e.message.includes("period_end")) throw new ApiError(400, "The billing period ends before it starts.");
    }
    throw e;
  }
}

/** The file the agent attached to one waiting. */
export const draftStatementFile = (id: string) => sendForBlob(householdPath(`/statement-drafts/${id}/file`));

type StatementRow = Json & { id: string; files?: FileRow[] };

/** A bill's statements, newest first. */
export async function listStatements(billId: string): Promise<BillStatement[]> {
  const bill = household().records.stored(billId);
  if (!bill) return [];
  const out: BillStatement[] = [];
  let cursor: string | null = null;
  do {
    const q = new URLSearchParams({ bill_id: bill, limit: "200", ...(cursor ? { cursor } : {}) });
    const page: { bill_statements: StatementRow[]; next_cursor: string | null } = await send(householdPath(`/bill-statements?${q}`));
    for (const r of page.bill_statements) {
      const file = r.files?.find((x) => x.status === "stored");
      out.push({ ...form(r), id: r.id, file: file ? { id: file.id, name: file.name ?? "Statement" } : null });
    }
    cursor = page.next_cursor ?? null;
  } while (cursor);
  return out;
}

export const statementFile = (s: BillStatement) => sendForBlob(householdPath(`/bill-statements/${s.id}/files/${s.file!.id}`));
export const removeStatement = (id: string) => send<void>(householdPath(`/bill-statements/${id}`), { method: "DELETE" });
