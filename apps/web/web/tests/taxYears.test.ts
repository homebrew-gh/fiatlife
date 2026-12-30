/** Finishing a year of paychecks: closing it, matching the W-2 and keeping the return, against a real server. */
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { downloadFile, uploadFile } from "../src/lib/files";
import { defaultSalaryConfig, parseSalaryRecord, SALARY_D_TAG, type PaycheckLogEntry, type SalaryConfig } from "../src/lib/salary";
import { api } from "../src/lib/server/api";
import * as session from "../src/lib/server/session";
import { closedYearOf, closeYear, emptyTaxYear, isClosed, listTaxYears, matchW2s, reopenYear, returnFor, saveTaxYear, taxFile, yearToFinish, type FinishedReturn } from "../src/lib/taxYears";
import { PASSWORD, startServer, type TestServer } from "./server";

const day = (y: number, m: number, d: number) => new Date(y, m - 1, d).getTime();
const check = (id: string, payDate: number, over: Partial<PaycheckLogEntry> = {}): PaycheckLogEntry => ({
  id, payDate, grossPay: 3000, netPay: 2095, totalTaxes: 605, totalPreTaxDeductions: 300,
  taxes: [{ id: "f", label: "Federal Income Tax", amount: 375 }, { id: "s", label: "OASDI", amount: 186 }, { id: "m", label: "Medicare", amount: 44 }],
  preTaxDeductions: [{ id: "k", label: "401k", amount: 300 }],
  ...over,
});
const w2 = { employer: "Acme", wages: 5400, federalWithheld: 750, socialSecurity: 372, medicare: 88, stateWithheld: 0 };
const finished: FinishedReturn = { filingStatus: "SINGLE", agi: 5400, taxableIncome: 0, totalTax: 0, federalWithheld: 750, refund: -12.5 };

describe("matching a W-2", () => {
  const logs = [check("a", day(2026, 1, 9)), check("b", day(2026, 1, 23))];
  it("agrees when the paychecks are all there", () => {
    const m = matchW2s(logs, [{ ...w2, federalWithheld: 750.4 }]);
    expect(m.map((l) => l.off)).toEqual([null, null, null, null]);
    expect(m[0]).toMatchObject({ paychecks: 5400, w2: 5400 });
  });
  it("shows what a missing paycheck leaves out, and adds up two W-2s", () => {
    expect(matchW2s(logs.slice(1), [w2]).map((l) => l.off)).toEqual([2700, 375, 186, 44]);
    expect(matchW2s(logs, [{ ...w2, wages: 2400 }, { ...w2, wages: 3000 }])[0]!.off).toBeNull();
  });
  it("doesn't call a tax missing when no paycheck itemizes it", () => {
    const lump = [check("a", day(2026, 1, 9), { taxes: [], grossPay: 5700 })];
    expect(matchW2s(lump, [w2])[1]).toEqual({ label: "Federal tax withheld (box 2)", paychecks: null, w2: 750, off: null });
  });
});

describe("which year to finish", () => {
  const c: SalaryConfig = { ...defaultSalaryConfig(), paycheckLog: [check("a", day(2026, 12, 25)), check("b", day(2027, 1, 8))] };
  it("is last year from January 1, until it is closed", () => {
    expect(yearToFinish(c, new Date(2026, 11, 31, 23, 59).getTime())).toBeNull();
    expect(yearToFinish(c, day(2027, 1, 1))).toBe(2026);
    expect(yearToFinish(closeYear(c, 2026), day(2027, 1, 1))).toBeNull();
    expect(yearToFinish({ ...c, paycheckLog: [] }, day(2027, 1, 1))).toBeNull();
  });
  it("locks only its own paychecks, until reopened", () => {
    const shut = closeYear(c, 2026);
    expect([closedYearOf(shut, day(2026, 12, 31)), closedYearOf(shut, day(2027, 1, 1)), closedYearOf(shut, day(2027, 1, 1), day(2026, 1, 1))]).toEqual([2026, null, 2026]);
    expect(closeYear(shut, 2026)).toBe(shut);
    expect(isClosed(reopenYear(shut, 2026), 2026)).toBe(false);
  });
  it("shows a spouse's joint return only when there is none of one's own", () => {
    const theirs = { ...emptyTaxYear(2026), owner: "them", finished: { ...finished, filingStatus: "MARRIED_FILING_JOINTLY" as const } };
    const own = { ...emptyTaxYear(2026), owner: "me", finished };
    expect(returnFor([theirs], "me", 2026)).toBe(theirs);
    expect(returnFor([theirs, own], "me", 2026)).toBe(own);
    expect(returnFor([{ ...theirs, finished }], "me", 2026)).toBeNull();
  });
});

describe("on the server", () => {
  let server: TestServer;
  beforeEach(async () => {
    server = await startServer({ golden: false });
    vi.stubGlobal("fetch", server.browser());
    vi.stubGlobal("location", { origin: server.url });
    await session.signInWithPassword("sam", PASSWORD);
    session.openHousehold("home");
  });
  afterEach(() => {
    vi.unstubAllGlobals();
    server.stop();
  });
  const load = async () => parseSalaryRecord((await api.listAppData([SALARY_D_TAG]))[0]!.plaintext!)!;
  const save = (c: SalaryConfig) => api.publishAppData({ d_tag: SALARY_D_TAG, plaintext: JSON.stringify(c) });

  it("keeps a closed year's paychecks as they are", async () => {
    await api.listAppData([SALARY_D_TAG]);
    await save({ ...defaultSalaryConfig(), id: "pay", paycheckLog: [check("a", day(2026, 12, 25)), check("b", day(2027, 1, 8))] });
    await save(closeYear(await load(), 2026));
    const shut = await load();
    expect(shut.closedYears).toEqual([{ year: 2026 }]);
    await expect(save({ ...shut, paycheckLog: shut.paycheckLog!.filter((e) => new Date(e.payDate).getFullYear() !== 2026) })).rejects.toThrow(/2026 is closed/);
    expect((await load()).paycheckLog).toHaveLength(2);
    const again = await load();
    await save({ ...reopenYear(again, 2026), paycheckLog: again.paycheckLog!.slice(0, 1) });
    const one = await load();
    expect(one.paycheckLog).toHaveLength(1);
    // Logged and closed in one save.
    await save(closeYear({ ...one, paycheckLog: [...one.paycheckLog!, check("c", day(2026, 12, 11))] }, 2026));
    const done = await load();
    expect([done.paycheckLog!.length, isClosed(done, 2026)]).toEqual([2, true]);
  });

  it("keeps a W-2 and a return with its file", async () => {
    expect(await listTaxYears()).toEqual([]);
    const first = await saveTaxYear({ ...emptyTaxYear(2026), w2s: [w2] });
    const sha256 = await uploadFile(new File(["%PDF-1.4 return"], "return.pdf", { type: "application/pdf" }));
    const both = await saveTaxYear({ ...first, finished, files: [{ role: "tax_return", sha256, name: "return.pdf" }] });
    expect(await listTaxYears()).toEqual([both]);
    expect(both).toMatchObject({ w2s: [w2], finished, shared: false, version: 2 });
    expect(await (await taxFile(both.files[0]!)).text()).toBe("%PDF-1.4 return");
    await expect(saveTaxYear(first)).rejects.toThrow();
    await expect(downloadFile(sha256)).rejects.toThrow();
  });
});
