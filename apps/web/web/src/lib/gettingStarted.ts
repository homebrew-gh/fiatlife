/** The Getting started card on Home: when it shows, and what ticks. Kept with the person's other settings. */
export type GettingStarted = {
  /** Ticked by the person. The first bill ticks itself. */
  phone: boolean;
  backup: boolean;
  closed: boolean;
};

export const GETTING_STARTED = "gettingStarted";
export const FRESH: GettingStarted = { phone: false, backup: false, closed: false };

/** What the settings hold, or null when the card was never started. */
export function readGettingStarted(flag: string | undefined): GettingStarted | null {
  if (!flag) return null;
  try {
    const k = JSON.parse(flag) as Partial<GettingStarted>;
    return { phone: k.phone === true, backup: k.backup === true, closed: k.closed === true };
  } catch {
    // Something is there, so it was started once: starting it again would be worse than leaving it closed.
    return { ...FRESH, closed: true };
  }
}

/** One kind of record the household can have. */
export type Loaded = { loading: boolean; error: string | null; some: boolean };

/**
 * Only for a household with nothing in it, and only once that is certain: a list that failed to load
 * looks empty too. After the start records don't matter, or adding the first bill would take the card away.
 */
export const startsNow = (kept: GettingStarted | null, lists: Loaded[]) => kept === null && lists.every((l) => !l.loading && !l.error && !l.some);

export const isShown = (s: GettingStarted | null, hasBill: boolean): s is GettingStarted => s !== null && !s.closed && !(hasBill && s.phone && s.backup);
