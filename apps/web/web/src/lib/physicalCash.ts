/** Cash held outside a bank (safe, wallet, envelope). Amount only. */

export const PHYSICAL_CASH_D_TAG_PREFIX = "fiatlife/cash/";

export type PhysicalCash = {
  id: string;
  name: string;
  /** Dollars, rounded to cents. */
  amount: number;
  notes: string;
  createdAt: number;
  updatedAt: number;
};

export function physicalCashDTag(id: string): string {
  return `${PHYSICAL_CASH_D_TAG_PREFIX}${id}`;
}

export function newPhysicalCashId(): string {
  return crypto.randomUUID();
}

/**
 * Parse a user-entered dollar amount ("1,500.50", "$20").
 * Returns null unless it is a non-negative amount with at most 2 decimals.
 */
export function parseUsdAmount(input: string): number | null {
  const text = input
    .trim()
    .replace(/[$,\s]/g, "")
    .replace(/usd$/i, "");
  const match = /^(\d+)(?:\.(\d{0,2}))?$/.exec(text);
  if (!match) return null;
  const dollars = Number(match[1]);
  const cents = Number((match[2] ?? "").padEnd(2, "0") || "0");
  if (!Number.isSafeInteger(dollars) || !Number.isSafeInteger(cents)) return null;
  return dollars + cents / 100;
}

export function totalPhysicalCash(holdings: PhysicalCash[]): number {
  return holdings.reduce((sum, holding) => sum + holding.amount, 0);
}

export function parsePhysicalCashRecord(
  dTag: string,
  plaintext: string,
): PhysicalCash | null {
  try {
    const parsed = JSON.parse(plaintext) as Record<string, unknown>;
    if (parsed.deleted === true) return null;
    const id = String(parsed.id ?? dTag.replace(PHYSICAL_CASH_D_TAG_PREFIX, ""));
    const name = String(parsed.name ?? "").trim();
    const amount = Number(parsed.amount ?? 0);
    if (!id || !name || !Number.isFinite(amount) || amount < 0) return null;
    return {
      id,
      name,
      amount: Math.round(amount * 100) / 100,
      notes: parsed.notes != null ? String(parsed.notes) : "",
      createdAt: Number(parsed.createdAt ?? 0),
      updatedAt: Number(parsed.updatedAt ?? 0),
    };
  } catch {
    return null;
  }
}

export function serializePhysicalCash(holding: PhysicalCash): string {
  return JSON.stringify(holding);
}
