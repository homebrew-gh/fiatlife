/** The Getting started card shows on a new server, and never on one that is in use. */
import { describe, expect, it } from "vitest";
import { FRESH, isShown, readGettingStarted, startsNow } from "../src/lib/gettingStarted";

const list = (over = {}) => ({ loading: false, error: null, some: false, ...over });

describe("the Getting started card", () => {
  it("starts only for a household with nothing in it", () => {
    expect(startsNow(null, [list(), list()])).toBe(true);
    expect(startsNow(null, [list(), list({ some: true })])).toBe(false);
  });

  it("waits until every list has loaded, and stays away when one couldn't", () => {
    expect(startsNow(null, [list(), list({ loading: true })])).toBe(false);
    expect(startsNow(null, [list(), list({ error: "The server can't be reached." })])).toBe(false);
  });

  it("is started once, so an emptied household doesn't bring it back", () => {
    expect(startsNow({ ...FRESH, closed: true }, [list()])).toBe(false);
    expect(startsNow(readGettingStarted("not JSON"), [list()])).toBe(false);
  });

  it("stays after the first bill, until everything is ticked or it is closed", () => {
    expect(isShown(FRESH, true)).toBe(true);
    expect(isShown({ ...FRESH, phone: true, backup: true }, false)).toBe(true);
    expect(isShown({ ...FRESH, phone: true, backup: true }, true)).toBe(false);
    expect(isShown({ ...FRESH, closed: true }, false)).toBe(false);
    expect(isShown(null, false)).toBe(false);
  });

  it("reads back what it saved", () => {
    const kept = { phone: true, backup: false, closed: false };
    expect(readGettingStarted(JSON.stringify(kept))).toEqual(kept);
    expect(readGettingStarted(undefined)).toBeNull();
  });
});
