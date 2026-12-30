/**
 * The records behind the screens, on FiatLife's own server.
 *
 * The screens load whole records and save whole records. A save here sends only the columns that
 * differ from what that screen last loaded, with the version it loaded. So two people editing
 * different fields don't undo each other, and editing the same record at the same time is refused
 * (409) rather than overwritten.
 */
import { parseBankAccountRecord } from "../bankAccount";
import { parseBillRecord } from "../bill";
import { parseBillerRecord } from "../biller";
import { parseBitcoinWalletRecord } from "../bitcoin";
import { budgetFingerprint, currentPeriodMonth, defaultBudgetConfig, mergeBudget, parseBudgetRecord, type BudgetConfig } from "../budget";
import { parseCreditAccountRecord } from "../creditAccount";
import { parseGoalRecord } from "../goal";
import { parsePhysicalCashRecord } from "../physicalCash";
import { parseSalaryRecord } from "../salary";
import { ApiError } from "../apiError";
import type { AppDataRecord } from "../api";
import { send as realSend, type Send } from "./http";
import { changes, same, toColumns, toMoney, toScreen, TYPES, type FileRow, type Ids, type Json, type Pending, type Row } from "./map";

type Kind = {
  type: string;
  /** Read a stored record as its screen does, so defaults the screen fills in don't look like edits. */
  parse: (tag: string, text: string) => unknown;
  /** One per person (always the caller's own), or one for the household. */
  single?: "person" | "household";
};

/** Record types by the address the screens use. */
const KINDS: [string, Kind][] = [
  ["fiatlife/biller/", { type: "company", parse: parseBillerRecord }],
  ["fiatlife/bill/", { type: "bill", parse: (t, p) => parseBillRecord(t, p)?.bill }],
  ["fiatlife/credit/", { type: "credit_account", parse: parseCreditAccountRecord }],
  ["fiatlife/settings/bank/", { type: "bank_account", parse: parseBankAccountRecord }],
  ["fiatlife/btc/", { type: "btc_wallet", parse: parseBitcoinWalletRecord }],
  ["fiatlife/cash/", { type: "cash_holding", parse: parsePhysicalCashRecord }],
  ["fiatlife/goal/", { type: "goal", parse: parseGoalRecord }],
  ["fiatlife/budget", { type: "monthly_budget", parse: (_t, p) => parseBudgetRecord(p), single: "household" }],
  ["fiatlife/salary", { type: "paycheck_settings", parse: (_t, p) => parseSalaryRecord(p), single: "person" }],
];
const SETTINGS = "fiatlife/settings/app";

/** Children kept as lists inside the screens' records. */
const CHILDREN: Record<string, { key: string; type: string; parent: string }[]> = {
  bill: [{ key: "paymentHistory", type: "bill_payment", parent: "bill_id" }],
  paycheck_settings: [
    { key: "payRateHistory", type: "pay_change", parent: "paycheck_settings_id" },
    { key: "paycheckLog", type: "paycheck", parent: "paycheck_settings_id" },
  ],
};

const RELOAD = "This page may not show the latest. Reload it, then make your change again.";

type FileIn = { role: string; sha256: string; name?: string; meta?: Json };

function filesFrom(type: string, rec: Json): FileIn[] | null {
  if (type === "paycheck") {
    return rec.attachmentHash ? [{ role: "paystub", sha256: String(rec.attachmentHash), ...(rec.attachmentLabel ? { name: String(rec.attachmentLabel) } : {}) }] : [];
  }
  if (type !== "bill" && type !== "credit_account") return null;
  const statements = (rec.statementEntries ?? []) as { hash: string; addedAt: number; label: string }[];
  return [
    ...((rec.attachmentHashes ?? []) as string[]).map((sha256) => ({ role: "attachment", sha256 })),
    ...statements.map((s) => ({
      role: "statement",
      sha256: s.hash,
      ...(s.label ? { name: s.label } : {}),
      meta: s.addedAt > 0 ? { added_utc: new Date(s.addedAt).toISOString() } : {},
    })),
  ];
}

function filesToScreen(type: string, files: FileRow[]): Json {
  const of = (role: string) => files.filter((f) => f.role === role);
  if (type === "paycheck") {
    const f = of("paystub")[0];
    return f ? { attachmentHash: f.sha256, attachmentLabel: f.name ?? undefined } : {};
  }
  if (type !== "bill" && type !== "credit_account") return {};
  return {
    attachmentHashes: of("attachment").map((f) => f.sha256),
    statementEntries: of("statement").map((f) => ({ hash: f.sha256, addedAt: Date.parse(String(f.meta.added_utc ?? "")) || 0, label: f.name ?? "Statement" })),
  };
}

type Budget = { key: string; target: unknown; manualSpent: unknown }[];

export class Records implements Ids {
  private rows = new Map<string, Map<string, Row>>();
  private prefs: { preferences: Json; version: number } | null = null;
  /** Types whose last save may have half happened: the next one needs a fresh copy to compare with. */
  private stale = new Set<string>();
  private wrote = false;
  private waiting = new Map<string, { type: string; row: string; col: string }[]>();
  private queue: Promise<unknown> = Promise.resolve();
  private toShown = new Map<string, string>();
  private toStored = new Map<string, string>();
  /** Raises and paychecks keep the ids they were made with: the paycheck screen reads meaning into them. */
  private entryIds = new Map<string, { shown: Map<string, string>; stored: Map<string, string> }>();

  /**
   * `keep` holds this tab's ids for records it made: the screens name a new record before the
   * server does, and go on using that name until the tab closes.
   */
  constructor(
    private slug: string,
    private send: <T>(path: string, opts?: Send) => Promise<T> = realSend,
    private keep?: Pick<Storage, "getItem" | "setItem">,
  ) {
    const saved = keep?.getItem(this.keepKey);
    for (const [own, server] of saved ? (JSON.parse(saved) as [string, string][]) : []) this.alias(own, server, false);
  }

  private get keepKey() {
    return `fiatlife.ids.${this.slug}`;
  }

  private alias(own: string, server: string, save = true) {
    this.toStored.set(own, server);
    this.toShown.set(server, own);
    if (save) this.keep?.setItem(this.keepKey, JSON.stringify([...this.toStored]));
  }

  shown = (id: string) => this.toShown.get(id) ?? id;
  /** The server makes version 7 ids; the screens make other ones, which mean nothing to it until saved. */
  stored = (id: string) => this.toStored.get(id) ?? (/^[0-9a-f]{8}-[0-9a-f]{4}-7/.test(id) ? id : undefined);

  /** One request at a time, in the order asked: each save needs the version the last one left. */
  private inTurn<T>(work: () => Promise<T>): Promise<T> {
    const next = this.queue.then(work, work);
    this.queue = next.catch(() => {});
    return next;
  }

  private path(type: string, id = "", rest = "") {
    return `/households/${encodeURIComponent(this.slug)}/${TYPES[type]!.plural}${id && `/${id}`}${rest}`;
  }

  private table(type: string): Map<string, Row> {
    let t = this.rows.get(type);
    if (!t) this.rows.set(type, (t = new Map()));
    return t;
  }

  /** Read every row of a type. The caller puts them in place once everything it needs has arrived. */
  private async load(type: string, owner?: string): Promise<Map<string, Row>> {
    const out = new Map<string, Row>();
    let cursor: string | null = null;
    do {
      const q = new URLSearchParams({ limit: "200", include_archived: "true", ...(owner ? { owner } : {}), ...(cursor ? { cursor } : {}) });
      const page: Json = await this.send<Json>(`${this.path(type)}?${q}`);
      const list = page[TYPES[type]!.plural.replace(/-/g, "_")];
      if (!Array.isArray(list)) throw new ApiError(0, "The server's answer couldn't be read.");
      for (const r of list as Row[]) out.set(r.id, r);
      cursor = (page.next_cursor as string | null) ?? null;
    } while (cursor);
    return out;
  }

  private entries(type: string) {
    let e = this.entryIds.get(type);
    if (!e) this.entryIds.set(type, (e = { shown: new Map(), stored: new Map() }));
    return e;
  }

  /** `client:<id>` when made here, `nostr:<event>/paycheck/<id>` when imported. */
  private entry(type: string, r: Row) {
    if (type !== "pay_change" && type !== "paycheck") return;
    const own = /^client:(.+)$/.exec(String(r.external_id))?.[1] ?? /^nostr:[^/]+\/[^/]+\/([^#].*)$/.exec(String(r.external_id))?.[1] ?? r.id;
    const e = this.entries(type);
    const id = e.stored.has(own) && e.stored.get(own) !== r.id ? r.id : own;
    e.shown.set(r.id, id);
    e.stored.set(id, r.id);
  }

  /** Load the records whose addresses start with one of `prefixes`, as the screens expect them. */
  list(prefixes: string[]): Promise<AppDataRecord[]> {
    return this.inTurn(async () => {
      const out: AppDataRecord[] = [];
      for (const prefix of prefixes) {
        if (prefix === SETTINGS) {
          this.prefs = await this.send(`/households/${encodeURIComponent(this.slug)}/preferences`);
          this.stale.delete(SETTINGS);
          out.push({ event_id: SETTINGS, d_tag: SETTINGS, ciphertext: "", plaintext: JSON.stringify(this.prefs!.preferences) });
          continue;
        }
        const kind = KINDS.find(([p]) => p === prefix)?.[1];
        if (!kind) throw new Error(`no records at ${prefix}`);
        // All or nothing: a screen that couldn't load keeps what it had, so its saves must still be
        // compared with that.
        const got: [string, Map<string, Row>][] = [];
        for (const t of [kind.type, ...(CHILDREN[kind.type] ?? []).map((c) => c.type)]) got.push([t, await this.load(t, kind.single === "person" ? "me" : undefined)]);
        for (const [t, rows] of got) {
          this.rows.set(t, rows);
          this.entryIds.delete(t);
          for (const r of rows.values()) this.entry(t, r);
        }
        this.stale.delete(kind.type);
        for (const row of this.table(kind.type).values()) {
          const rec = this.whole(kind.type, row);
          out.push({ event_id: row.id, d_tag: kind.single ? prefix : `${prefix}${rec.id}`, ciphertext: "", plaintext: JSON.stringify(rec) });
        }
      }
      return out;
    });
  }

  private childRows(type: string, parent: string, id: string): Row[] {
    const list = [...this.table(type).values()].filter((r) => r[parent] === id);
    const by = type === "bill_payment" ? "paid_date" : type === "paycheck" ? "pay_date" : "effective_date";
    return list.sort((a, b) => (String(a[by]) + a.id < String(b[by]) + b.id ? -1 : 1));
  }

  /** A row with its files and children, as the screens keep it. */
  private whole(type: string, row: Row): Json {
    const rec: Json = { ...toScreen(type, row, this), ...filesToScreen(type, row.files ?? []) };
    if (type === "monthly_budget") {
      rec.categoryBudgets = (row.categories as Json[]).map((c) => ({ key: c.key, kind: c.kind, target: Number(c.target), manualSpent: Number(c.manual_spent) }));
    }
    for (const c of CHILDREN[type] ?? []) {
      rec[c.key] = this.childRows(c.type, c.parent, row.id).map((r) => {
        const child: Json = { ...toScreen(c.type, r, this), ...filesToScreen(c.type, r.files ?? []) };
        delete child.createdAt;
        delete child.updatedAt;
        if (c.type === "bill_payment") delete child.id;
        else child.id = this.entries(c.type).shown.get(r.id) ?? r.id;
        // The screens treat a missing number and an empty one differently.
        return Object.fromEntries(Object.entries(child).filter(([, v]) => v !== null));
      });
    }
    return rec;
  }

  private columns(type: string, rec: Json): { cols: Json; pending: Pending[] } {
    const out = toColumns(type, rec, this);
    const files = filesFrom(type, rec);
    if (files) out.cols.files = files;
    if (type === "monthly_budget") {
      out.cols.categories = ((rec.categoryBudgets ?? []) as Budget).map((c) => ({ key: c.key, target: toMoney(c.target) ?? "0.00", manual_spent: toMoney(c.manualSpent) ?? "0.00" }));
    }
    return out;
  }

  private async create(type: string, rec: Json, extra: Json, own: string): Promise<Row> {
    const { cols, pending } = this.columns(type, rec);
    const body: Json = { ...cols, ...extra, external_id: `client:${own}` };
    // Everything in the household is shared unless someone says otherwise (SCHEMA §11, Q5).
    if (!Object.keys(extra).length) body.visibility = "household";
    const row = await this.write<Row>(this.path(type), { method: "POST", json: body });
    this.table(type).set(row.id, row);
    if (Object.keys(extra).length) {
      this.entry(type, row);
      return row;
    }
    this.alias(own, row.id);
    this.wait(type, row.id, pending);
    await this.settle(own);
    return this.table(type).get(row.id)!;
  }

  private wait(type: string, row: string, pending: Pending[]) {
    for (const p of pending) this.waiting.set(p.id, [...(this.waiting.get(p.id) ?? []), { type, row, col: p.col }]);
  }

  /** Two new records can name each other; the first saved gets its link once the second exists. */
  private async settle(own: string) {
    const list = this.waiting.get(own) ?? [];
    this.waiting.delete(own);
    for (const w of list) {
      const row = this.table(w.type).get(w.row);
      if (row && row[w.col] == null) await this.patch(w.type, row, { [w.col]: this.stored(own) });
    }
  }

  private async patch(type: string, row: Row, json: Json): Promise<Row> {
    const next = await this.write<Row>(this.path(type, row.id), { method: "PATCH", json: { ...json, expected_version: row.version } });
    this.table(type).set(next.id, next);
    return next;
  }

  private async remove(type: string, row: Row) {
    await this.write(this.path(type, row.id), { method: "DELETE" });
    this.table(type).delete(row.id);
  }

  private async write<T>(path: string, opts: Send): Promise<T> {
    const out = await this.send<T>(path, opts);
    this.wrote = true;
    return out;
  }

  /**
   * Save a record as a screen has it; `{"deleted": true}` deletes it. `since` is the copy the screen
   * started from, for the budget, which two people may be editing at once.
   */
  save(tag: string, text: string, since?: string): Promise<void> {
    return this.inTurn(async () => {
      const found = tag === SETTINGS ? null : KINDS.find(([p, k]) => (k.single ? tag === p : tag.startsWith(p)));
      if (found === undefined) throw new Error(`nowhere to save ${tag}`);
      const type = found ? found[1].type : SETTINGS;
      if (!(found ? this.rows.has(type) : this.prefs) || this.stale.has(type)) throw new ApiError(409, RELOAD);
      this.wrote = false;
      try {
        const rec = JSON.parse(text) as Json;
        if (type === "monthly_budget" && !rec.deleted) await this.saveBudget(text, since);
        else await (found ? this.saveRecord(tag, rec, ...found) : this.savePrefs(rec));
      } catch (e) {
        // The server refused the first write: nothing happened. Anything else may be half done.
        const refused = e instanceof ApiError && e.status >= 400 && e.status < 500;
        if (this.wrote || !refused) this.stale.add(type);
        throw e;
      }
    });
  }

  private async saveRecord(tag: string, rec: Json, prefix: string, kind: Kind): Promise<void> {
    const table = this.table(kind.type);
    const own = kind.single ? String(rec.id || crypto.randomUUID()) : tag.slice(prefix.length);
    let row = kind.single ? this.first(kind.type) : table.get(this.stored(own) ?? "");
    if (rec.deleted === true) {
      if (row) await this.remove(kind.type, row);
      return;
    }
    if (!row) {
      row = await this.create(kind.type, rec, {}, own);
      await this.saveChildren(kind.type, row, rec);
      return;
    }
    const before = JSON.parse(JSON.stringify(kind.parse(tag, JSON.stringify(this.whole(kind.type, row))) ?? {})) as Json;
    const old = this.columns(kind.type, before).cols;
    const { cols, pending } = this.columns(kind.type, rec);
    this.wait(kind.type, row.id, pending);
    const edit = changes(old, cols);
    if (kind.type === "bill") row = await this.pay(row, before, rec, edit);
    // A year closes after its paychecks are saved, and opens before.
    const closing = Array.isArray(edit.closed_years) && edit.closed_years.length > ((old.closed_years ?? []) as Json[]).length ? { closed_years: edit.closed_years } : null;
    if (closing) delete edit.closed_years;
    if (Object.keys(edit).length) row = await this.patch(kind.type, row, edit);
    await this.saveChildren(kind.type, row, rec);
    if (closing) await this.patch(kind.type, row, closing);
  }

  /** Only what this screen changed goes onto the budget as it is now, however often that moves. */
  private async saveBudget(text: string, since?: string) {
    const type = "monthly_budget";
    const now = parseBudgetRecord(text)!;
    const current = (): BudgetConfig | null => {
      const row = this.first(type);
      return row ? parseBudgetRecord(JSON.stringify(this.whole(type, row))) : null;
    };
    const was = (since ? parseBudgetRecord(since) : current()) ?? { ...defaultBudgetConfig(), periodMonth: now.periodMonth };
    if (this.first(type) && budgetFingerprint(was) === budgetFingerprint(now)) return;
    for (let tries = 0; ; tries++) {
      const row = this.first(type);
      const base = current();
      const next = mergeBudget(base ?? defaultBudgetConfig(), was, now, currentPeriodMonth());
      try {
        if (!row || !base) return void (await this.create(type, next, {}, crypto.randomUUID()));
        const edit = changes(this.columns(type, base).cols, this.columns(type, next).cols);
        if (Object.keys(edit).length) await this.patch(type, row, edit);
        return;
      } catch (e) {
        // Someone else saved first: put the same edits on theirs.
        if (!(e instanceof ApiError && e.status === 409) || tries === 5) throw e;
        this.rows.set(type, await this.load(type));
      }
    }
  }

  private first(type: string): Row | undefined {
    return [...this.table(type).values()][0];
  }

  /** Marking a bill paid: the payment and the bill's paid state are one write on the server. */
  private async pay(row: Row, before: Json, rec: Json, edit: Json): Promise<Row> {
    const { added, gone } = this.payments(before, rec);
    const one = added[0];
    if (edit.is_paid !== true || added.length !== 1 || gone.length || !one || Number(one.amount) <= 0) return row;
    const next = await this.write<Row>(this.path("bill", row.id, "/pay"), {
      method: "POST",
      json: { paid_date: one.paid_date, amount: one.amount, expected_version: row.version },
    });
    this.table("bill").set(next.id, next);
    delete edit.is_paid;
    if (edit.last_paid_date === next.last_paid_date) delete edit.last_paid_date;
    await this.findPayment(row.id, one);
    return next;
  }

  /**
   * The answer to `pay` is the bill, so look its payment up. Only that one: a payment someone else
   * logged isn't on this screen, and must not look like one this screen took away.
   */
  private async findPayment(bill: string, paid: Json) {
    const table = this.table("bill_payment");
    let cursor: string | null = null;
    do {
      const q = new URLSearchParams({ bill_id: bill, limit: "200", ...(cursor ? { cursor } : {}) });
      const page: Json = await this.send<Json>(`${this.path("bill_payment")}?${q}`);
      const mine = (page.bill_payments as Row[])
        .filter((r) => !table.has(r.id) && r.paid_date === paid.paid_date && r.amount === paid.amount)
        .sort((a, b) => (a.id < b.id ? 1 : -1))[0];
      if (mine) return void table.set(mine.id, mine);
      cursor = (page.next_cursor as string | null) ?? null;
    } while (cursor);
    throw new ApiError(0, RELOAD);
  }

  /** Payments have no ids on the screens: match them by day and amount. */
  private payments(before: Json, rec: Json): { added: Json[]; gone: Json[] } {
    const cols = (r: Json) => ((r.paymentHistory ?? []) as Json[]).map((p) => toColumns("bill_payment", p, this).cols);
    const gone = cols(before);
    const added = cols(rec).filter((p) => {
      const i = gone.findIndex((g) => same(g, p));
      if (i >= 0) gone.splice(i, 1);
      return i < 0;
    });
    return { added, gone };
  }

  private async saveChildren(type: string, row: Row, rec: Json) {
    for (const c of CHILDREN[type] ?? []) {
      const have = this.childRows(c.type, c.parent, row.id);
      if (c.type === "bill_payment") {
        // Against the rows as they are now: `pay` may have saved one already.
        const now = { paymentHistory: have.map((r) => toScreen(c.type, r, this)) };
        const { added, gone } = this.payments(now, rec);
        for (const g of gone) {
          const r = this.childRows(c.type, c.parent, row.id).find((x) => same(toColumns(c.type, toScreen(c.type, x, this), this).cols, g));
          if (r) await this.remove(c.type, r);
        }
        for (const a of added) {
          const made = await this.write<Row>(this.path(c.type), { method: "POST", json: { ...a, [c.parent]: row.id, external_id: `client:${crypto.randomUUID()}` } });
          this.table(c.type).set(made.id, made);
        }
        continue;
      }
      const list = (rec[c.key] ?? []) as Json[];
      const ids = this.entries(c.type).stored;
      const kept = new Set(list.map((e) => ids.get(String(e.id))));
      for (const r of have) if (!kept.has(r.id)) await this.remove(c.type, r);
      for (const e of list) {
        const r = this.table(c.type).get(ids.get(String(e.id)) ?? "");
        if (!r) {
          await this.create(c.type, e, { [c.parent]: row.id }, String(e.id));
          continue;
        }
        const was = this.columns(c.type, { ...toScreen(c.type, r, this), ...filesToScreen(c.type, r.files ?? []) }).cols;
        const edit = changes(was, this.columns(c.type, e).cols);
        if (Object.keys(edit).length) await this.patch(c.type, r, edit);
      }
    }
  }

  private async savePrefs(rec: Json) {
    const path = `/households/${encodeURIComponent(this.slug)}/preferences`;
    const { blossomUrl: _gone, updatedAt: _time, ...mine } = rec;
    const preferences = { ...this.prefs!.preferences, ...mine };
    const { version } = await this.write<{ version: number }>(path, { method: "PUT", json: { preferences, expected_version: this.prefs!.version } });
    this.prefs = { preferences, version };
  }

  /**
   * Whose a record is: a bill is its tagged person's, else whoever's entered it, as the server's
   * `owner` filter has it. Undefined for a joint one: it is nobody's alone (SCHEMA §1.6).
   */
  person(type: string, id: string): string | undefined {
    const row = this.table(type).get(this.stored(id) ?? "");
    if (!row || row.joint === true) return undefined;
    return String((type === "bill" && row.person_user_id) || row.owner_user_id);
  }

  /** The records of a type that `user` entered. */
  own(type: string, user: string): { id: string; name: string; joint: boolean; shared: boolean }[] {
    return [...this.table(type).values()]
      .filter((r) => r.owner_user_id === user)
      .map((r) => ({ id: this.shown(r.id), name: String(r.name), joint: r.joint === true, shared: r.visibility === "household" }));
  }

  /** Mark a shared account as both people's, or as its owner's again. */
  setJoint(type: string, id: string, joint: boolean): Promise<void> {
    return this.inTurn(async () => {
      const row = this.table(type).get(this.stored(id) ?? "");
      if (!row) throw new ApiError(409, RELOAD);
      await this.patch(type, row, { joint });
    });
  }

  /** Another person's paycheck, as far as they share it. For reading: nothing here can be saved. */
  async payOf(user: string): Promise<Json | null> {
    const other = new Records(this.slug, this.send);
    const read = async (type: string) => other.rows.set(type, await other.load(type, user));
    for (const t of ["paycheck_settings", "pay_change", "paycheck"]) await read(t);
    const row = [...other.table("paycheck_settings").values()][0];
    return row ? other.whole("paycheck_settings", row) : null;
  }

  /** Where a file is served: under any record that names it. */
  filePath(sha256: string): string | undefined {
    for (const type of ["bill", "credit_account", "paycheck"]) {
      for (const row of this.table(type).values()) {
        const f = row.files?.find((x) => x.sha256 === sha256 && x.status === "stored");
        if (f) return this.path(type, row.id, `/files/${f.id}`);
      }
    }
    return undefined;
  }
}
