import { describe, expect, it } from "vitest";
import { changes, fromDate, same, toDate, toMoney } from "../src/lib/server/map";

describe("money", () => {
  it.each([
    [0, "0.00"], [12, "12.00"], [0.1 + 0.2, "0.30"], [1.005, "1.01"], [-1.005, "-1.01"], [333.333333333333, "333.33"],
    [1e-7, "0.00"], [-0.001, "0.00"], [1234567890123.45, "1234567890123.45"], [1e21, null], ["12.5", "12.50"],
    [null, null], ["", null], [NaN, null], [Infinity, null],
  ])("%s is %s", (v, want) => expect(toMoney(v)).toBe(want));
});

describe("dates", () => {
  it("every day of three years comes back the same, clock changes included", () => {
    for (let d = new Date(2025, 0, 1); d.getFullYear() < 2028; d.setDate(d.getDate() + 1)) {
      const s = toDate(d.getTime())!;
      expect(toDate(fromDate(s))).toBe(s);
      expect(toDate(new Date(d.getFullYear(), d.getMonth(), d.getDate(), 23, 59).getTime())).toBe(s);
    }
  });
  it("0 and nonsense are not set", () => expect([0, null, NaN, "x"].map(toDate)).toEqual([null, null, null, null]));
});

it("what changed doesn't depend on the order of keys, or on undefined", () => {
  expect(same({ a: 1, b: [{ c: 2, d: 3 }] }, { b: [{ d: 3, c: 2, e: undefined }], a: 1 })).toBe(true);
  expect(changes({ a: 1, b: null }, { a: 1, b: null, c: null, d: 0 })).toEqual({ d: 0 });
});
