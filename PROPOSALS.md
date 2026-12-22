# Proposals

Changes to, or extensions of, a shared mechanism (BACKEND.md, homebrew-server, PLAN.md, the export
format) that FiatLife's spec needs, each with a suggested fix. Each waits for Sam's answer before it
is built. App-only choices that touch no shared mechanism are in [`SCHEMA.md`](SCHEMA.md) itself;
Sam's answers to the questions are in SCHEMA §11. Numbered `F` so they don't collide with CypherLog's `P`.

Status: **all accepted by Sam: F11 on 20 Dec 2026 (with bills always shared), F1–F10 and F12 on
21 Dec 2026.** An accepted change to `homebrew-server` is made in that repo, with its tests, before
FiatLife builds on it. Wording changes to `homebrew-transition` are made there.

| # | Proposal | Changes | Needed by |
|---|---|---|---|
| F1 | An import writer in the crate | homebrew-server | M2 |
| F2 | Provenance for scheduled jobs: `job:<kind>` | BACKEND §4, homebrew-server | M4 |
| F3 | Per-person stored secrets | BACKEND §9, homebrew-server | M2 |
| F4 | A timestamp field kind | homebrew-server | M1 |
| F5 | Shared test vectors for logic built three times | FiatLife (web, Android, server) | M1 |
| F6 | Import IDs for records that split, and re-imports by address | BACKEND §4, §15 | M2 |
| F7 | Household records are editable by contributors | FiatLife (as CypherLog P4) | M1 |
| F8 | Importing from an export zip, tested on synthetic data | BACKEND §15 | M2 |
| F9 | `fiatlife:budget` for home-project budgets | PLAN, FiatLife | Declined: the budget stays in CypherLog |
| F10 | The export can't support the salary fold it asks for | `docs/EXPORT_FORMAT.md`, the current exporter | Wording only (Q7: one version) |
| F11 | Two-person households: mine, theirs and combined | FiatLife (optionally an `owner` list filter in the crate) | M1 (server), M5/M6 (apps) |
| F12 | A shared bill may name a private account | homebrew-server, BACKEND §16 rule 1 | M1 |
| F13 | A job that fails part way should write nothing | homebrew-server | M4 |
| F14 | One budget for the household | FiatLife | M5 |
| F15 | An agent may sort transactions without asking each time | BACKEND §5 ("agents only draft") | Transactions |

## F1. An import writer in the crate

**Today.** The crate's `records::create` writes as the caller: `created_by` is `user:<id>` (or the
token), `created_utc` is now, `version` is 1, and every reference column must already name an
existing row. Nothing in the crate writes `importer:<name>` provenance, although BACKEND §4 and §15
require it. CypherLog had no importer (its P1), so nobody needed it yet.

**Need.** FiatLife's importer must write rows with `created_by = updated_by = 'importer:nostr'`,
`created_utc`/`updated_utc` from the payload, and references resolved to rows created in the same
run. Records point at each other in cycles (a bill names its credit account, the account names its
payment bill), so "create, then edit to add the reference" would leave imported rows at `version` 2
and spend two change numbers each.

**Proposal.** Add to `homebrew-server`'s `records` module an import entry point used only by
importers, never by a route a token can reach:

- `records::import_rows(tx, state, importer: &str, person, household, rows)`, where each row names
  its type, its pre-assigned UUIDv7 `id` (so references resolve before insert), its fields,
  `external_id`, `created_utc` and `updated_utc`. It runs every field and audience check the normal
  create runs, refuses a malformed `importer` name, keeps unknown fields in `extensions_json`,
  applies the creator-keyed `external_id` rule (CypherLog P7), returns `Existing` for a repeated
  `external_id`, and takes one change number per row.
- Every write through it records `importer:<name>`; `creator_user_id` and `owner_user_id` are the
  person.

NoMoXcel and ERV have relay data too (PLAN step 5), so both will need the same thing; that is why it
belongs in the crate rather than in FiatLife. The run bookkeeping (`import_runs`, `import_items`)
and the mapping stay in FiatLife: they depend on each app's export.

**Other options.** (a) Write FiatLife's own SQL inserts: a second copy of the crate's validation and
feed rules, which HS §1 exists to prevent. (b) Create-then-edit with the normal API: wrong
provenance and version 2 rows.

## F2. Provenance for scheduled jobs: `job:<kind>`

**BACKEND §4** lists three kinds of writer: `user:<id>`, `agent:<token id>`, `importer:<name>`.

**Need.** FiatLife's server changes records on its own: `simplefin_sync` updates linked balances
every 6 hours, and `bill_due_scan` moves `next_due_date`. Neither is a person, an agent or an
importer, and calling them `user:<id>` would claim Sam typed a balance Sam never typed.

**Proposal.** A fourth form, `job:<kind>` (`job:simplefin_sync`), for writes a registered job makes
on its own schedule. A job's record write goes through the same `expected_version` path as anyone's
(B §12's fenced commit plus the record's version), so it never overwrites a newer edit. BACKEND §4's
list and the crate's provenance check gain the form. CypherLog's `due_scan` would use it too
(today it changes only derived dates).

## F3. Per-person stored secrets

**BACKEND §9** lists "SimpleFIN access" among stored secrets, and the crate's `credentials` table
already has `owner_user_id` and `household_id` columns. But the crate exposes credentials only
through `/admin/credentials` (admin sessions) and `server_credential(kind)` (server-wide).

**Need.** A SimpleFIN access URL is one person's read access to their bank accounts. It must not be
something an admin can list, replace or delete for someone else, and the person must be able to
connect and disconnect it themselves.

**Proposal.** In `homebrew-server`'s `secrets` module:

- `store_user_credential(tx, state, user, household, kind, label, secret) -> id` and
  `open_user_credential(tx, state, id, user, household, kind) -> Option<Zeroizing<String>>`, binding
  owner and household in the associated data as `credential_ad` already does;
- `/admin/credentials` lists only server-wide rows (`owner_user_id IS NULL`), so admins never see
  that a person's credential exists;
- an app's own routes (FiatLife's `/simplefin`) decide how a person manages theirs; the crate
  provides no generic per-person route, since what a credential is for is app-specific.

The rotation, `needs_reentry` and "never shown" rules are unchanged and cover these rows already.

## F4. A timestamp field kind

**The crate's `Kind`** has `Date` (`YYYY-MM-DD`) but no instant. FiatLife has several
(`cancelled_utc`, `balance_as_of_utc`, `simplefin_balance_as_of_utc`, `statement_balance_as_of_utc`).

**Proposal.** `Kind::Timestamp`: ISO 8601 UTC with `Z`, up to millisecond precision, validated
strictly (B §4 "Dates"). Stored as `TEXT`, which sorts correctly. Without it each app checks these
as free text in a hook.

## F5. Shared test vectors for logic built three times

**CLAUDE.md** already says FiatLife's domain logic is written twice (Kotlin and TypeScript) and must
agree. The server needs two pieces of it (SCHEMA ground rule 6): the bill schedule, for
`next_due_date`, cards and `bill_due` notices, and net worth, for its card and MCP tool. That makes a
third copy, in Rust.

**Proposal.** One JSON file per piece, `docs/vectors/bill_schedule.json` and
`docs/vectors/net_worth.json`: inputs (a bill or the record set, "today", a time zone) and the
expected outputs. Each of the three test suites reads the same file and must pass it unchanged
(INVARIANTS F10). The vectors are written from today's TypeScript and Kotlin behaviour; where those
two disagree, the case goes to Sam rather than being decided quietly. Anyone changing the rule
changes the vectors and all three implementations in the same change.

**Other options.** (a) Move the logic to the server and make the clients call it: breaks Android
offline use and is a larger change than this rework. (b) No server copy: then the server can't send
bill-due notices (BACKEND §10 names that event for FiatLife) or show due dates on cards.

## F6. Import IDs for records that split, and re-imports by address

**BACKEND §4 and §15** say each imported record keeps `external_id = "nostr:<event id>"` and
"re-sending the same one is a no-op". Two FiatLife cases don't fit that sentence alone:

1. **One event, many rows.** `fiatlife/salary` becomes one settings row, a row per raise and a row
   per logged paycheck; a bill becomes its row plus a row per payment. They can't all carry the same
   `external_id` (it is unique per table, and the parts must be told apart).
2. **A newer export.** On a replaceable event, the event id changes with every edit, but the record
   (its address, `kind:pubkey:d`) is the same. If Sam imports, keeps using the old app for a few
   days, exports again and imports again, keying only on the event id would create a second copy of
   every record Sam changed.

**Proposal.**
- A part gets `nostr:<event id>/<part>`, where `<part>` names the row inside the payload
  (`paycheck/<entry id>`, `payment/#3`); SCHEMA §8.4 lists them. The crate's `external_id` check
  already allows `/` and `#`.
- The importer also remembers each imported **address** (`import_items`, SCHEMA §8.9). An address
  seen before with a new event id is reported `changed_since_import` and not written: the server's
  copy may have been edited since, and silently replacing it would lose that. The report lists them
  so Sam can re-enter or accept the difference.
- BACKEND §4 could say "an importer whose source records have their own stable identity also keys
  on it", and §15 that a part of a record uses `"<system>:<id>/<part>"`. That wording is a proposal
  for homebrew-transition.

## F7. Household records are editable by contributors

**Accepted for CypherLog as its P4.** TimeStamp lets only an entry's owner change it; BACKEND
doesn't say.

**Proposal.** FiatLife uses the crate's `EditPolicy::HouseholdContributors`, like CypherLog: a
household member with role `owner` or `contributor` may edit a `household` bill, mark it paid,
attach a statement or add a link; only the record's owner changes its visibility or hard-deletes it
(SCHEMA §1.4). Reason: shared household bills are shared work. It changes nothing for Sam alone. If Sam prefers the stricter rule for
money, the crate's `OwnerOnly` is one line.

## F8. Importing from an export zip, tested on synthetic data

**BACKEND §15** has the client (browser or Android, where the signer is) fetch events from relays,
decrypt them with the signer, and post decrypted batches to `POST /households/{slug}/import/nostr`.
It asks for "a test that imports a recorded set of real events twice".

**What FiatLife does instead.** The current FiatLife server already holds the key and already made
the export (`docs/EXPORT_FORMAT.md`), so the new server imports that zip:
`POST /households/{slug}/import/export-zip` and `fiatlife import --zip` (SCHEMA §8). Reasons:

- Sam's data is already exported and checked (1 relay, 62 events, 0 failures); importing that file
  means the numbers Sam compared are the numbers being imported.
- No client has to talk to relays or decrypt again, so the import works the same from a browser, a
  phone or the command line, and the new web app never needs relay code.
- The zip carries `raw.jsonl`, so the server can still prove which signed events each record came
  from (SCHEMA §8.1).

And instead of recorded real events, the tests use generated zips plus one golden zip made by
today's exporter from synthetic events (INVARIANTS "Test data"), per Sam's rule that real data never
enters tests. The route name differs from BACKEND's (`import/export-zip`, not `import/nostr`) because
the body is a different thing; `GET …/import/report` becomes `GET …/import/runs/{id}`, since a person
may run a dry run and a real run.

**Affects.** FiatLife only. BACKEND §15 could say an app may import from its own export file when
its current server can produce one; that would be a proposal for homebrew-transition. NoMoXcel and
ERV have servers that hold the key today too, so they could follow the same path.

## F9. `fiatlife:budget` for home-project budgets

**Decision (Sam, 22 Dec 2026):** declined. A home project's budget stays in CypherLog; FiatLife supplies
what was paid, from payments linked to the project (SCHEMA §2.19).

**PLAN** says FiatLife owns "budgets (including home-project budgets)", and its thin slice links a
CypherLog project to `fiatlife:budget:<id>` with a "spent $12,400 of $15,000" card. **Today's FiatLife
has no such record**: its only budget is the monthly category budget (`fiatlife/budget`), one per
person, with no name, total or "spent" of its own.

**Proposal.** The monthly budget is imported as type `monthly_budget` (SCHEMA §2.9), keeping the
name `budget` free. In M8, FiatLife adds a `budget` record type for a named, bounded budget (name,
amount, optional dates, and what counts as spent: linked bills' payments and manually added
expenses), with the card PLAN describes, and links it to the CypherLog project. Nothing is imported
into it; it is new. The spec for it is written at M8's start and reviewed like this one.

**Affects.** PLAN's thin slice wording ("FiatLife's Rust server adds the card endpoint only") is
slightly short: it needs the record type too.

## F10. The export can't support the salary fold it asks for

**`docs/EXPORT_FORMAT.md`** ("What `records.json` does not do") tells the importer to redo the
salary fold (keep `paycheckLog`, `payRateHistory` and `id` from an older copy when the newest has
them empty) "from `raw.jsonl`". But `raw.jsonl` holds the events as relays hold them, NIP-44
ciphertext, and the new server never has the key to open them. `records.json` has only the newest
decrypted copy.

**Sam's answer (Q7): `versions = 1`.** Only the wording change below is needed.

**Proposal.**
- If Sam's manifest shows `counts.by_type.salary.versions = 1` (likely with one relay, since a
  relay keeps only the newest version of a replaceable event), nothing is needed: there is nothing
  to fold. The importer imports it.
- Otherwise, the importer refuses the salary record (`refused_salary_fold_needed`, SCHEMA §8.4) and
  Sam re-exports from a build whose `records.json` carries, for `fiatlife/salary` only, every
  decrypted version (`"all_versions": [{event_id, created_at, data}]`). That is a small change to
  today's exporter (export format 1.1, additive), which is code in the current app; making it needs
  Sam's go-ahead, since the current app stays untouched until the import is verified.
- Either way, `docs/EXPORT_FORMAT.md` is corrected: the fold can be redone only from decrypted
  versions.

## F11. Two-person households: mine, theirs and combined

**Asked for by Sam, 20 Dec 2026:** add a second person, and see combined and separate numbers.

**How much is already there.** Most of it. The crate already has households, invitations, roles
and per-record visibility (BACKEND §4, §5); FiatLife's spec already gives every record one owner and
keeps paycheck settings one per person (SCHEMA §1.5; the budget was too, until F14). A second person is an
invitation, their own sign-in, and (if they have one) their own export imported into the same
household. Nothing in the importer or the tables has to change for that.

**What FiatLife adds** (SCHEMA §1.6):
- an `owner=me|<user id>|all` filter on every list and derived route, so the apps can offer
  Mine / Theirs / Combined from the same data;
- `by_person` (and `joint`) breakdowns on `/net-worth` and `/bills/due`;
- bills always shared, with a `person_user_id` tag for whose bill it is (Sam, 20 Dec 2026);
- bill coverage (`none`, `full`, `partial`, plus who pays), so a bill someone else pays you back for
  stays visible but leaves the totals (Sam's example: a son's phone line);
- a `joint` flag for accounts that belong to both, so they aren't counted as one person's;
- `POST …/share`, to share many of one's own records at once.

**Bills are the exception: always shared.** Sam decided on 20 Dec 2026 that every bill is visible to the whole household, because the household's picture is wrong with any bill missing. That makes bills a FiatLife rule that sets visibility rather than letting the owner choose; BACKEND §4 lets an app add narrower rules, and this is a fixed one instead, so it is recorded here. It also means a second person joining sees every existing bill.

**The rule for everything else.** Combined numbers include only what each person has shared
(`household`). That keeps BACKEND's rule that a total never counts something the viewer can't see,
and it means each person decides what the other sees: a private side account stays out of the
combined net worth for the other person, though its owner still sees it in their own figures.

**Cost.** Small on the server (a filter, two breakdowns, one column, one bulk route, and their
tests, INVARIANTS F15), all in M1. Most of the work is in the apps: a Mine / Theirs / Combined
switch on the dashboard, net worth, bills and paycheck screens (M5, M6). Paycheck and tax math stays
per person; combined take-home is the sum of both people's shared paychecks. Filing jointly is
already a setting on each person's paycheck settings.

**Later, if wanted (not in this rework):** splitting a joint bill's payments by person, which would get
its own proposal. One household-wide budget was the other; it is now F14.

**Crate option.** The `owner` filter can be built with the crate's existing `list_filter` hook. If
NoMoXcel or ERV want the same filter, it could move into the crate's generic list route instead.

## F12. A shared bill may name a private account

**Accepted by Sam, 21 Dec 2026.** Bills are always shared (F11), but the crate refuses any reference
from a `household` record to a `private` one, and refuses to narrow a record that a `household`
record names. So a bill couldn't be linked to a bank account, card or company its owner keeps
private.

**Proposal.** A reference field can opt in to being *masked* in the crate (off by default, so no
other app changes). A masked field may name a private record its writer can see; anyone who can't see
the target gets `{"private": true}` instead of the id. SCHEMA §1.3 has the full rule.

**What it gives up.** BACKEND §16 rule 1 says hidden and missing are identical. A masked reference
tells the other person that a private account exists, and nothing else about it. The target itself
still answers exactly as missing.

## F13. A job that fails part way should write nothing

**Status: accepted by Sam and built, 21 Dec 2026** (homebrew-gh/homebrew-server#5). Found while building M4.

**Problem.** The crate's `jobs::commit` runs the job's writes and the "done" mark in one transaction,
but when the job's own part returned an error, `commit` still committed what it had written so far
(`Ok(Err(e))` inside `db.write`). BACKEND §16 rule 5 says a write is all or nothing.

**Proposal.** `commit` rolls back when the job's part fails. FiatLife's own workaround is gone.

**CypherLog** is pinned to an older version with the same bug. From reading its code, a database error
part way through its daily scan could record a reminder as queued when it wasn't. It gets the fix when
its pin moves.

## F14. One budget for the household

**Status: Sam agreed to build it now, 21 Dec 2026**; built, for Sam's review with M5.

**Problem.** The spec kept a budget per person and added the two together for the combined view. A
couple who each budget $800 for the same groceries would see $1,600.

**Proposal.** The household has one budget (SCHEMA §1.5, §2.9). It is always shared, as bills are;
everyone in the household edits it; and it is measured against the take-home pay each person shares.
Each member gets a personal spending line for their own money. Everyone sees that line's amounts, not
what they were spent on. Paycheck settings stay one per person.

**Cost.** One index, one always-shared flag and one key form on the server, changed in the first
migration because no FiatLife server holds real data yet. The importer leaves out a second person's
budget rather than refuse their whole export. Android gets the same screen in M6. Today's relay app is
unchanged.

## F15. An agent may sort transactions without asking each time

**Status: asked for by Sam, 21 Dec 2026** ("one of things i would like that agent to take care of is
categorizing transactions, since this is a laborious process"); built, for Sam's review.

**Problem.** Agents only draft: every change waits for a person's approval. Approving a hundred
categories one by one is the same labor as choosing them.

**Proposal.** Two of FiatLife's routes take an agent's `draft` scope and act at once: setting categories,
and keeping merchant rules. Both are narrow. A category is not a record and changes no amount, balance,
bill or budget target. The agent can't change what a person chose or a person's rule covers, every category
says which key set it, and each run can be undone in one step. Tokens still never hold `write`, and
everything else an agent proposes is still a draft.

**The other way** was a draft per batch, approved in one press. It is safer and slower; it can still be
added as a setting if Sam wants to see each batch first.

## Findings in today's code

Not proposals, and not fixed in this pass (spec only). Each is something the import or the rework
has to account for.

1. **The web app looks unable to see or save physical cash.** `is_browser_d_tag`
   (`apps/web/server/src/fiatlife_tags.rs`) doesn't include `fiatlife/cash/`, and
   `/api/nostr/app-data` uses it both to filter what it returns and to refuse what it publishes. So
   cash holdings saved on Android never reach the web app, and saving one from the web would be
   refused. (Read from the code, not run.) The export scopes by the `fiatlife/` prefix, so cash
   records are in the zip and will import.
2. **`NIP.md` is out of date.** It documents bills, goals and salary only; the code also writes
   billers, credit accounts, BTC wallets, cash, the budget, bank accounts, app settings, the
   SimpleFIN share and CypherLog-deleted markers. `docs/EXPORT_FORMAT.md` and SCHEMA §8.4 are the
   complete list.
3. **The budget's `kind` is spelled differently by the two clients.** The web writes `"bill"` and
   `"variable"`; Android's `BudgetCategoryKind` enum is `BILL`/`VARIABLE` and its `Json` has no
   `coerceInputValues`, so Android looks likely to fail decoding a budget the web saved (the
   repository catches the error). The importer derives `kind` from the key and accepts either
   spelling (SCHEMA §2.9).
4. **Dates depend on the device's time zone.** Calendar dates are stored as local-midnight epoch
   milliseconds in whichever zone the phone or browser was in. The importer needs one zone to read
   them (Q4: `America/New_York`) and reports any that aren't midnight there.
5. **PLAN step 0 (public-read Blossom attachments)** is moot for Sam's data: Sam's export references
   no Blossom files. STATUS.md in homebrew-transition could say so; the importer still handles
   files for anyone who has them.
