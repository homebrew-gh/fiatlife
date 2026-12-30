# Invariants

The rules FiatLife's server must never break. [`SCHEMA.md`](SCHEMA.md) says what the system is;
this file says what must stay true while it changes. Status: **accepted by Sam, 21 Dec 2026**.
Each test lands in the milestone named in [`MILESTONES.md`](MILESTONES.md); until then its name here
is the planned one.

**For anyone changing the code (people or agents):**
- A change that adds a route, a writer, a record type, a credential path or an import mapping must
  still pass every test below.
- If a rule has to change, change this file and its test in the same commit, and say why.
- The reviewer owns these tests. Never weaken, skip or delete one to make it pass.
- Each test is written first and seen to fail (against the empty server, or with its guard
  reverted), then made to pass. Reports give exact pass and fail counts.
- Mechanisms are specified, not invented: the shared ones in `homebrew-transition/BACKEND.md` and
  `homebrew-server/SPEC.md`, FiatLife's own in `SCHEMA.md`. A new mechanism is proposed in
  [`PROPOSALS.md`](PROPOSALS.md) first.
- **Tests use synthetic data only.** Every export zip in the tests is generated (§ Test data). Sam's
  real export is used once, by Sam, in M3, and is never copied into the repo, a fixture, a log or a
  test.

A failing test's message starts with the rule it guards, e.g. `[B8]` or `[F2]`.

## Part B: BACKEND.md §16, as they apply here

Rules 1–19 of BACKEND.md §16 hold for FiatLife exactly as written there. Where the mechanism lives
in the shared crate, the crate's own test proves it in general (homebrew-server `SPEC.md` §6);
FiatLife's test proves it over **FiatLife's** routes and record types.

| Rule | What FiatLife's test adds | Planned tests | Milestone |
|---|---|---|---|
| B1 Hidden is the same as missing | Every route in `openapi.json` and every MCP tool, for each of the 13 record types, answers byte-identically for a missing ID, another household's record, another member's private record, a soft-deleted record (non-owner), a hidden parent's child, and a record a token's visibilities exclude. Also the SimpleFIN and import routes for another person. Callers: other member, reader, other household's member, admin, `mcp`/`api`/`peer_app` tokens | `TestInvHiddenEqualsMissingSweep`, `TestInvSweepCoversEveryRouteAndType` | M1 |
| B2 Derived data follows its source | Cards, `/bills/due`, `/net-worth` and its history, `/companies/{id}/history`, search hits, `linked_from`, list filters and the feed never count, sum, date or name a record the caller can't see | `TestInvDerivedFollowsSource` | M1 |
| B3 Import IDs never cross owners | `external_id` (`client:…`, `nostr:…`) per (household, creator) on every table; another person's identical value is no match and no oracle. Includes the importer: Sam importing a zip whose event ids another member already imported writes Sam's own rows and learns nothing | `TestInvExternalIDNoCrossOwner`, `TestInvImportIDsPerPerson` | M1, M2 |
| B4 Unknown fields survive | Unknown fields on create or edit, and unknown payload fields from the import, come back unchanged after edits, visibility changes, cascades, drafts and export | `TestInvUnknownFieldsSurvive` | M1, M2 |
| B5 Validate before writing | Every create, edit, cascade, payment, link, file attach, approve and import run writes all of it or nothing, including when the database step fails after any statement (failure injection on every write path, the importer's included) | `TestInvFailedWriteLeavesNothing`, `TestInvFailureInjectionCoversEveryWritePath` | M1, M2 |
| B6 Tokens can't become people | No token reaches account, token, admin, invitation, SimpleFIN or import routes; agents only draft, for every record type | `TestInvTokensCantBecomePeople` | M1 |
| B7 Every route is classified | The sweep lists every FiatLife route with its class and fails on an unclassified one; `openapi.json` matches | `TestInvRouteTableCoversEveryRoute`, `TestOpenAPIMatchesRoutes` | M1 |
| B8 Step-up and credential removal | Crate test, plus: disconnecting SimpleFIN needs a step-up | `TestInvSimpleFinDisconnectNeedsStepUp` plus crate | M1, M4 |
| B9 The server decides its own URL | Crate test | crate | — |
| B10 Password guesses are limited | Crate test | crate | — |
| B11 Cookie writes need Origin and JSON | Every FiatLife write route, the file upload and the import upload included (both have binary bodies, so they use the crate's `binary_body` route option: the matching `Origin` is still required, only the JSON content type isn't) | `TestInvCookieWritesNeedOriginAndJSON` | M1, M2 |
| B12 Secrets stay encrypted | FiatLife's own: see F6 | F6 tests plus crate | M2, M4 |
| B13 Background work is never lost | `bill_due_scan`, `balance_day`, `simplefin_sync` and `btc_price` commit only while holding their lease; a lost lease writes nothing; a job's record write never overwrites a newer edit | `TestInvJobsFencedCommit`, `TestInvJobWritesUseExpectedVersion` | M1, M4 |
| B14 The server reaches out only where allowed | SimpleFIN only through the user-URL client (never local), the mempool only when allowlisted; the importer makes no outbound request at all; no URL in a record is ever fetched | `TestInvOutboundOnlyWhereAllowed`, `TestInvImportMakesNoRequests` | M2, M4 |
| B15 Email can't flood or find | Crate test | crate | — |
| B16 Migrations are crash-safe | FiatLife's own migrations re-run safely after a crash between applying and recording | `TestInvMigrationsRerunnable` | M1 |
| B17 A backup restores | The restore drill with FiatLife data (imported and hand-made): back up, keep writing, restore, every client's cursor answers `410` and a full listing equals the restored database | `TestDrillRestore` | M1 |
| B18 Kill -9 never corrupts | At least 200 kills under mixed FiatLife writes (creates, payments, cascades, files, import runs); after each restart `PRAGMA integrity_check` is `ok`, counts match what was acknowledged, and no import run is half-written | `TestDrillKillLoop` | M2 |
| B19 Every sweep and drill proves it exercised something | Each test above fails if it covered fewer routes, types, callers, kills, operations or import records than its own floor | (in each test) | all |

## Part F: FiatLife's own rules

### F1. The import's counts match
- For every EF type, the report's outcomes add up to `manifest.counts.by_type.<type>.records`, and
  `in_export` equals the manifest's numbers.
- `written` + `already_present` for a type equals its `live` count, minus the documented skips
  (CypherLog subscriptions hidden or merged, §8.7; `salary_fold_needed`).
- Rows per table equal what the payloads say: `bills` = live `bill` + CypherLog winners;
  `bill_payments` = the sum of `paymentHistory` lengths plus `fiatlife_payment` tags;
  `paycheck_settings` = 1 per live salary; `pay_changes` = `payRateHistory` length; `paychecks` =
  `paycheckLog` length; one row per live record for every other type.
- `expected_in_app` (what the app shows today, computed from the zip by the clients' own rules)
  equals the rows written, type by type. The generator (§ Test data) also computes it
  independently, from what it put in the zip, and the two must agree.
- Tests: `TestImportCountsMatchManifest`, `a_large_export_imports_whole`.

### F2. Running the import again creates nothing new
- The same zip, a second time: every outcome is `already_present` or the same skip as before; the
  database's row counts, every row's `version`, `updated_utc` and `change_seq`,
  `server_meta.change_seq`, `record_files` and `files/` are byte-for-byte what they were.
- The same, after Sam edited, soft-deleted and hard-deleted some imported rows in between: nothing
  is overwritten, restored or recreated.
- A newer export (some records changed, some added, some tombstoned): changed addresses are
  `changed_since_import` and written nowhere; new addresses import; newly tombstoned ones are
  reported and change nothing on the server.
- Two runs at once for the same person: one finishes, the other waits or is refused; the database
  ends as if they ran one after the other.
- A dry run, then a real run, then the same zip again: the dry run wrote nothing (only its
  `import_runs` row), and the third run creates nothing.
- Tests: `TestImportTwiceCreatesNothing` (with the dry run, and edits in between),
  `TestImportNewerExportChangesNothingExisting`, `TestImportConcurrentRunsSerialize`.

### F3. Nothing in the export is lost
- Every record in `records.json` ends in exactly one outcome, in the report and, unless it was refused,
  in `import_items` (non-dry runs). No record is silently dropped.
- **Round trip:** for every live record that became rows, rebuilding the payload from its row(s),
  their `record_files` and `extensions_json`, with the inverse of SCHEMA §8.5's transforms, gives a
  JSON value equal to the export's `data` (numbers compared by their decimal value, key order
  ignored). The salary record is rebuilt from its settings, pay changes and paychecks together.
  The only differences allowed are the documented ones: the old `id` (kept in `import_items`), the
  `[STORED AS SECRET]` placeholder, and `normalizedName`/budget `kind` where SCHEMA T8 recomputes
  them (the sent value then sits in extensions).
- Every hash in a record's file fields is a `record_files` row: `stored` when its blob was in the zip,
  `missing` otherwise. (Older versions are ciphertext the server can't open.) A `missing` file stays so
  until its bytes are uploaded, even when someone else's identical file is here. A blob in the zip that
  only an unknown field names is listed (`unplaced_files`); one no record names is counted. Neither is
  stored.
- `failed` records and unknown types are listed by `d` tag and event id; their raw events are
  untouched in the zip Sam keeps.
- Tests: `TestImportCountsMatchManifest`, `TestImportRoundTripsEveryPayload`,
  `TestImportKeepsEveryFileReference`, `the_real_exporters_zip_imports`, `a_large_export_imports_whole`.

### F4. Deleted things stay deleted
- A `tombstoned` record never becomes a row, in any table, live or soft-deleted.
- A CypherLog subscription that a `cypherlog_deleted` record marks deleted never becomes a bill, in
  either of the two ways the apps read the marker (its `d` tag suffix and its payload's `dTag`).
- A legacy subscription and a kind-37004 subscription with the same raw id become one bill, the
  newer one, never two.
- Tests: `TestImportTombstonesNeverLive`, `TestImportCypherLogDeletedHonoured`,
  `TestImportCypherLogDuplicatesMergeToOne`.

### F5. A bad zip writes nothing
- Each refusal in SCHEMA §8.1 (layout, format, counts disagreeing with the manifest, a pubkey that
  isn't the importer's, an event id missing from `raw.jsonl`, a bad id or signature, a kind or
  `d` tag that disagrees, a blob whose bytes don't match its name, a zip bomb or a path escape)
  leaves the database, `files/` and `staging/` exactly as they were, and answers a fixed error (one
  for a key that isn't the importer's, one for everything else) that doesn't echo the zip's content.
- A record that can't be mapped (a value no rule in §8.5 accepts) refuses the whole run in the
  validation pass, before anything is written, and the report names its `d` tag.
- Tests: `TestImportRefusesBadZips` (one case per refusal, each seen to fail before its guard
  exists), `TestImportRefusesOthersExport`, `TestImportValidatesEverythingFirst`.

### F6. The SimpleFIN access URL is a secret everywhere
- After importing a zip that holds the URL, the URL's text (and its password part on its own) is
  found nowhere in the data folder (`fiatlife.db`, its WAL, `backups/`, `staging/`), the server's
  log, any response (the report, `/simplefin`, records, cards, the feed, search, export) or any MCP
  result. It is only in the `credentials` row, sealed, and that row opens only for its own
  (row, owner, household, kind).
- The same for any other value the export lists in `secret_fields`.
- A redacted export (`"[REDACTED]"`) creates no credential and no connection, and says so in the
  report.
- The SimpleFIN routes and job never return, log or put into a job payload the URL; a failed
  fetch shows one fixed text.
- Tests: `TestInvSimpleFinUrlNeverLeaves` (grep for the URL across every place listed, after an
  import, a backup and an export), `TestInvSimpleFinUrlStaysSealed` (the same after a connect, syncs
  and failed syncs), `TestImportRedactedSecretMakesNoCredential`,
  `TestInvSimpleFinCredentialBoundToRow`.

### F7. The zip never outlives its run
- The zip is never written to disk. After a run ends (ok, refused or failed), `staging/` holds nothing
  of it and `files/` holds no file without its row. After a crash mid-run, the next start makes both
  true before serving.
- No backup, export or log line holds the zip or any decrypted payload from it; the report and
  `import_items` hold counts, event ids and `d` tags only.
- Tests: `TestImportStagingCleanedEveryWay` (ok, refused, failed, killed mid-run),
  `TestImportReportHoldsNoContent`.

### F8. Imported records belong to the person who imported them
- Every imported row has `owner_user_id` = `creator_user_id` = the importer, `created_by =
  'importer:nostr'`, and the visibility SCHEMA §8.2 names (`household`, Q5). A household member who didn't import
  sees them only when they are `household`, and never through any other person's import.
- Only a household `owner` with a session can import; tokens, readers and contributors get the
  same answer as for a missing route.
- Tests: `TestImportOwnershipAndProvenance`, `TestImportNeedsOwnerSession`.

### F9. The server never writes to relays
- No code path in the server publishes, edits or deletes a relay event, and the importer opens no
  connection at all. The only outgoing Nostr traffic is NIP-17 notifications from the server's own
  key.
- Tests: `TestInvServerNeverPublishesRecords`.

### F10. Due dates agree with the rule, in all three implementations
- After any write to a bill or its payments, and after each daily scan, `next_due_date` equals what
  the bill schedule rule computes from the stored data.
- The Rust rule, `billSchedule.ts` and Android's schedule code all pass the same vectors file
  (`docs/vectors/bill_schedule.json`), which covers every frequency and recurrence unit, month ends
  (31st in a 30-day month, February), cancellation, paid and unpaid, and DST changes in the bill's
  zone. The same holds for net worth (`docs/vectors/net_worth.json`).
- `fiatlife check` recomputes every `next_due_date` and reports any difference (a date is right if it is
  what the rule gives now, or gave at the household's last daily scan, since dates move at midnight); after any sequence
  of operations it finds none.
- Tests: `TestInvDueDatesMatchTheRule`, `TestBillScheduleVectors` (Rust), `billSchedule.vectors.test.ts`
  (web), `BillScheduleVectorsTest` (Android), `TestInvCheckFindsNoDrift`.

### F11. Money is exact
- No money column is ever read, summed or written through a floating-point type on the server.
  Sums of any number of amounts equal the exact decimal sum (property test with amounts like
  `0.1`, `0.2`, `19.99`, up to 8 places and 15 digits).
- The importer's T1 rule turns every JSON number spelling the clients have written (`12`, `12.5`,
  `0.30000000000000004`, `1e-7`, `-0.0`) into the documented decimal, and records every rounding.
- Tests: `TestInvMoneySumsAreExact`, `TestImportMoneySpellings`.

### F12. Notifications carry no record content and go once
- No `bill_due` or `simplefin_failed` message, on any channel, contains a bill's name, company,
  amount, date, account name or ID.
- Each person gets at most one `bill_due` per (bill, due date, threshold), however often the scan
  runs and across restarts and `cleanup`.
- Tests: `TestInvNotificationsCarryNoContent`, `TestInvDueNoticesSentOnce`.

### F13. SimpleFIN sync stays inside its limits and its person
- At most 24 fetches per connection per home-zone day and none within an hour of the last, counted
  across manual and scheduled syncs.
- A sync changes only the connection owner's records linked by `simplefin_account_key`, never
  replaces a balance with an older one, and leaves a manual debt balance alone until the
  institution reports a different amount.
- Tests: `TestInvSimpleFinRateLimit`, `TestInvSimpleFinTouchesOnlyLinkedOwnRecords`,
  `TestInvSimpleFinBalanceRules`.

### F14. One paycheck settings per person
- A second live `paycheck_settings` row for the same person and household is `409`; another person's
  row never causes it. (The budget is one per household: F16.)
- Tests: `TestInvOnePerPerson`.

### F15. Mine, theirs and combined add up, and show only what was shared
- In a two-person household, for `/net-worth`, `/bills/due` and every list: `owner=all` equals the
  union of `owner=me` and `owner=<other>` as each caller sees them, and every `by_person` part
  (including `joint`) sums to the combined total, exactly.
- The other person's private records never appear in any view, total, breakdown or count for the
  caller; asking for `owner=<other>` when they shared nothing looks the same as when they own
  nothing, and a user id outside the household looks the same again.
- Every bill, bill payment and bill statement is `household`, whatever path wrote it (create, edit, draft approve, import, bulk share); `person_user_id` names a member of the bill's household or is NULL.
- Every bill total counts the amount less its covered part (`full`: nothing; `partial`: `amount − covered_amount`), while lists still show the bill with its full amount.
- A bill naming a private account, card or company shows a caller who can't see it only
  `{"private": true}`, on every route, the feed, drafts, search, cards, export and MCP; that caller
  can't set, replace or clear it, and an edit of theirs leaves it as it was (SCHEMA §1.3). This is
  the only exception to B1; the target itself still answers as missing.
- `joint` can't be set on a private record; narrowing a joint record clears nothing silently (it is
  refused until `joint` is turned off).
- `POST …/share` changes only the caller's own records, all or none.
- Tests: `TestInvHouseholdViewsAddUp`, `TestInvHouseholdViewsHidePrivate`,
  `TestInvJointNeedsHousehold`, `TestInvBulkShareOwnOnly`, `TestInvBillsAlwaysShared`,
  `TestInvCoveredBillsLeaveTotals`, `TestInvMaskedReferenceRevealsNothing`.

### F16. One household budget, seen and edited by everyone in it
- A household has at most one live `monthly_budgets` row; a second is `409`, whoever asks. It is always
  `household`: a create, edit, share or draft that would make it private is refused.
- Any contributor may edit it. Two people's edits at the same time are both kept.
- A personal line names a member. An outsider's id and a made-up one are refused alike.
- Another person's import never changes it.
- Tests: `TestInvOneHouseholdBudget`, `personal_spending_is_a_members`,
  `a_second_persons_budget_stays_in_their_zip` (`server/tests/budget.rs`), and
  `apps/web/web/tests/budget.test.ts`.

### F17. The past is as private as the present
- `/net-worth/history` counts and names only accounts the caller can see now, on every past day; an
  account made private, or deleted, leaves all of them. `owner=me` plus `owner=<other>` is `owner=all`.
- Its last day equals `/net-worth`. A day keeps its last write, its own home price and its own bitcoin
  price; a day the server was off reads as the day before.
- Tests: `TestInvBalanceHistory`, `TestInvBalanceHistoryFollowsSharing`, `TestInvBalanceDayFenced`
  (`server/tests/balances.rs`).

### F18. Transactions are private to their account, and an agent sorts only what nobody chose
- A transaction is seen, counted, searched and changed only by people who can see its account now. A
  hidden one and a missing one answer the same. Merchant rules are shown only to the person whose they
  are, and another member's rule reaches shared accounts only.
- Fetching again adds nothing twice, whether a pending charge posts under a new id or amount or the bank
  renumbers everything, and what a person chose stays with it. Nothing is kept from an account nobody linked.
- An agent's key (`draft`, never `write`) sets a category only where no person or rule has, changes only
  rules an agent made, and touches nothing else. Each run can be undone by its person, and only them.
- The server records a bill payment on its own only for a merchant a person has said pays that bill, and
  only when nothing is in doubt (SCHEMA §2.18): not while pending, not at another price, not when another
  bill or another charge fits. One undone or deleted isn't recorded again. What was learned on a private
  account reaches nobody else's (Sam, 29 Dec 2026).
- Tests: `TestInvTransactionsSavedOnce`, `TestInvAgentSortsOnlyWhatNobodyChose`,
  `TestInvTransactionsFollowTheirAccount`, `what_the_server_can_tell_by_itself`,
  `spending_splits_and_bills`, `a_yes_marks_the_next_ones_paid`, `a_charge_in_doubt_is_asked_about`,
  `a_payment_recorded_by_hand_stands`, `what_a_private_account_taught_stays_there` (`server/tests/transactions.rs`).

### F19. A payment linked to CypherLog reveals nothing its viewer couldn't already see
- Another app's key gets linked payments only, each on an account its person can see now. A payment on
  someone's private account is absent from the list, the total, the count and the first date. Agents' keys
  can't read or change links.
- A business or project private in CypherLog is never linked on a shared account, by hand or by rule, and
  nobody is told of a link whose name CypherLog won't show them, except whoever set it.
- A rule never replaces what a person chose, "none" included.
- With CypherLog missing, stopped or not connected, everything else works as before.
- Tests: `TestInvLinkedPaymentsHidePrivateAccounts`, `TestInvCypherLogKeyReadsLinkedPaymentsOnly`,
  `TestInvLinkRulesNeverOverrideAPerson`, `without_cypherlog_everything_else_works`,
  `a_payment_has_one_business_and_one_project` (`server/tests/links.rs`).

### F20. A wallet that follows NoMoXcel shows its total, once, to those who may see it
- Its sats are what NoMoXcel last told its owner's key. Nobody types over them, and no second wallet the
  person can see follows the same one.
- NoMoXcel stopped, a key turned down or a wallet missing there leaves the last total and its time. Never zero.
- A shared wallet never follows one private in NoMoXcel and never counts a coin only its owner sees there,
  sharing it later included.
- Tests: `a_linked_wallet_follows_nomoxcel_and_counts_once`, `the_last_total_stays_when_nomoxcel_is_away`,
  `a_shared_wallet_shows_shared_coins_only`, `a_failed_link_or_reading_changes_nothing`
  (`server/tests/nomoxcel.rs`).

### F21. A bill follows its newest statement, once a person has added it
- What an agent submits changes nothing until its person adds it, and an agent's key can't. The draft and its
  file answer as missing to every other key and person, and knowing the file's hash opens it to nobody else.
- A bill has one statement for each due date. The newest sets its amount and date; an older one, or one
  removed, changes nothing.
- A statement paid early, by hand or by its charge, stays paid. One left unpaid stays due on its own date.
  Taking the payment back makes it due again.
- Tests: `an_agent_enters_a_bill_and_a_person_adds_it`, `a_bill_the_agent_cant_find_waits_for_the_person`,
  `the_bill_follows_its_newest_statement_until_it_is_paid`, `a_statement_entered_after_it_was_paid_is_paid`,
  `the_charge_for_a_statement_marks_it_paid`, `TestInvStatementsStayWithTheirDraft`
  (`server/tests/statements.rs`), and `apps/web/web/tests/billStatements.test.ts`.

### F22. A closed year stays as it is, and a tax return stays with its person
- While a year is closed, the server refuses to add, change, move, delete or bring back a paycheck in it, whoever
  asks. Its person can reopen it. The apps save a year's paychecks before closing it, and reopen it before changing them.
- A person's W-2s, tax return and their files are theirs. The household sees them only when that person shares
  them, and only that person can change them. No agent's key can read, find or add them, shared or not, and
  knowing a file's hash opens it to nobody.
- Tests: `TestInvTaxReturnsStayPrivate`, `a_year_is_saved_changed_and_taken_away`,
  `a_closed_years_paychecks_stay_as_they_are` (`server/tests/taxes.rs`), `apps/web/web/tests/taxYears.test.ts`,
  and `RecordStoreTest` on the phone.

### F23. Tax figures count only once a person uses them
- What an agent proposes changes no calculation until a person of the household saves it, and no key can save,
  discard or remove figures. Figures sent again get a new id, so what a person uses is what they saw.
- Figures that can't be right are refused. A year without its own uses the last year's, and the apps say so.
- The web app and the phone work out the same from them, and the phone keeps them for when it is offline.
- Tests: `TestInvTaxFiguresCountOnlyOnceAPersonUsesThem`, `figures_that_cant_be_right_are_refused`
  (`server/tests/figures.rs`), `apps/web/web/tests/taxFigures.test.ts`, and `RecordStoreTest` on the phone.

## Test data

All import tests build their zips in code, never from real data:

- **`ExportZipBuilder`** (in `server/tests/common/`) writes EF format-1 zips from a description
  (records with status, versions, deletions, failures, blobs, secrets included or redacted). It
  signs `raw.jsonl` lines with a throwaway key made per test, so signatures verify, and can break
  any single property on purpose for F5's cases.
- **A golden zip made by the real exporter.** One fixture was produced by 0.4's
  `apps/web/server/src/export.rs` code path (its test harness, against a fake relay serving
  synthetic events), and is checked in. The exporter and the script that ran it are in the Git history. It proves the importer
  reads what the exporter actually writes, not only our reading of the document.
- **A large generated export** (at least 2,000 records across every type, with 1,000 paychecks in
  one salary and 50 blobs) for the counts, round-trip and kill-loop tests.
- Floors (B19): the round-trip test fails if it compared fewer than every live record of every type
  in the golden and large zips; the refusal test fails if it ran fewer cases than SCHEMA §8.1 lists.

## Which tests enforce which rule

Filled in as each test lands: one row per rule, listing every test that guards it and its status.
A rule with no passing test keeps its milestone "In review".

| Rule | Tests (file) | Status |
|---|---|---|
| B1 | `TestInvHiddenEqualsMissingSweep`, `TestInvSweepCoversEveryRouteAndType` (privacy), `TestInvFilesFollowTheirRecord`, `TestInvFileHashMustMatch` (files) | Passing (21 Dec 2026) |
| B2 | `TestInvDerivedFollowsSource` (derived) | Passing (21 Dec 2026) |
| B3 | `TestInvExternalIDNoCrossOwner` (records), `TestInvImportIDsPerPerson` (import) | Passing (21 Dec 2026) |
| B4 | `TestInvUnknownFieldsSurvive` (records), `imported_unknown_fields_survive_edits` (import) | Passing (21 Dec 2026) |
| B5 | `TestInvFailedWriteLeavesNothing`, `TestInvFailureInjectionCoversEveryWritePath` (writes), `TestImportFailureLeavesNothing`, `TestImportValidatesEverythingFirst` (import_safety), `a_failed_write_changes_nothing` (integrations), `a_failed_scan_changes_nothing` (notices) | Passing (21 Dec 2026) |
| B6 | `TestInvTokensCantBecomePeople` (auth) | Passing (21 Dec 2026) |
| B7 | `TestInvRouteTableCoversEveryRoute` (auth), `TestOpenAPIMatchesRoutes` (openapi) | Passing (21 Dec 2026) |
| B8 | `TestInvSimpleFinDisconnectNeedsStepUp` (integrations) | Passing (21 Dec 2026) |
| B11 | `TestInvCookieWritesNeedOriginAndJSON` (auth), the import upload included | Passing (21 Dec 2026) |
| B13 | `TestInvJobsFencedCommit` (notices), `TestInvJobWritesUseExpectedVersion`, `a_late_answer_is_dropped` (integrations) | Passing (21 Dec 2026) |
| B14 | `TestInvImportMakesNoRequests` (import), the source check in `TestInvServerNeverPublishesRecords` (outside). `TestInvOutboundOnlyWhereAllowed` (integrations) | Passing (21 Dec 2026) |
| B16 | `TestInvMigrationsRerunnable` (migrations) | Passing (21 Dec 2026) |
| B17 | `TestDrillRestore` (drills, `--features drills`) | Passing (21 Dec 2026) |
| B18 | `TestDrillKillLoop` (drills, `--features drills`) | Passing (21 Dec 2026) |
| B19 | A floor inside each sweep above | Passing (21 Dec 2026) |
| F1 | `TestImportCountsMatchManifest`, `a_large_export_imports_whole`, `the_real_exporters_zip_imports` (import) | Passing (21 Dec 2026) |
| F2 | `TestImportTwiceCreatesNothing`, `TestImportNewerExportChangesNothingExisting`, `TestImportConcurrentRunsSerialize` (import) | Passing (21 Dec 2026) |
| F3 | `TestImportRoundTripsEveryPayload`, `TestImportKeepsEveryFileReference`, `the_real_exporters_zip_imports` (import) | Passing (21 Dec 2026) |
| F4 | `TestImportTombstonesNeverLive`, `TestImportCypherLogDeletedHonoured`, `TestImportCypherLogDuplicatesMergeToOne` (import) | Passing (21 Dec 2026) |
| F5 | `TestImportRefusesBadZips`, `TestImportRefusesOthersExport`, `TestImportValidatesEverythingFirst` (import_safety) | Passing (21 Dec 2026) |
| F6 | `TestInvSimpleFinUrlNeverLeaves`, `TestImportRedactedSecretMakesNoCredential` (import_safety), `TestInvSimpleFinUrlStaysSealed`, `TestInvSimpleFinCredentialBoundToRow` (integrations) | Passing (21 Dec 2026) |
| F7 | `TestImportStagingCleanedEveryWay`, `TestImportFailureLeavesNothing`, `TestImportReportHoldsNoContent` (import_safety), and after every kill in `TestDrillKillLoop` | Passing (21 Dec 2026) |
| F8 | `TestImportOwnershipAndProvenance`, `TestImportNeedsOwnerSession` (import) | Passing (21 Dec 2026) |
| F9 | `TestInvServerNeverPublishesRecords` (outside) | Passing (21 Dec 2026) |
| F10 | `TestInvDueDatesMatchTheRule` (bills), `TestBillScheduleVectors`, `TestNetWorthVectors` (vectors), `TestInvCheckFindsNoDrift`, `check_before_the_days_scan_is_quiet` (notices). **Open:** the web and Android suites don't read the vectors files yet | Passing in part (21 Dec 2026) |
| F11 | `TestInvMoneySumsAreExact` (vectors); `TestImportMoneySpellings` (import_safety) | Passing (21 Dec 2026) |
| F12 | `TestInvNotificationsCarryNoContent`, `TestInvDueNoticesSentOnce` (notices), `TestInvSimpleFinFailureNoticeOnce` (integrations). Checked by email; the crate's own tests cover the other channel kinds, which get the same fixed text | Passing (21 Dec 2026) |
| F13 | `TestInvSimpleFinRateLimit`, `TestInvSimpleFinTouchesOnlyLinkedOwnRecords`, `TestInvSimpleFinBalanceRules`, `an_imported_connection_syncs` (integrations) | Passing (21 Dec 2026) |
| F14 | `TestInvOnePerPerson` (smoke) | Passing (21 Dec 2026) |
| F15 | `TestInvHouseholdViewsAddUp`, `TestInvHouseholdViewsHidePrivate`, `TestInvJointNeedsHousehold`, `TestInvBulkShareOwnOnly`, `TestInvMaskedReferenceRevealsNothing` (household), `TestInvBillsAlwaysShared`, `TestInvCoveredBillsLeaveTotals` (bills) | Passing (21 Dec 2026) |
| F16 | `TestInvOneHouseholdBudget`, `personal_spending_is_a_members`, `a_second_persons_budget_stays_in_their_zip` (budget), `apps/web/web/tests/budget.test.ts` | Passing (21 Dec 2026) |
| F17 | `TestInvBalanceHistory`, `TestInvBalanceHistoryFollowsSharing`, `TestInvBalanceDayFenced` (balances) | Passing (21 Dec 2026) |
| F18 | `TestInvTransactionsSavedOnce`, `TestInvAgentSortsOnlyWhatNobodyChose`, `TestInvTransactionsFollowTheirAccount`, `what_the_server_can_tell_by_itself`, `spending_splits_and_bills` (transactions) | Passing (21 Dec 2026) |
| F19 | `TestInvLinkedPaymentsHidePrivateAccounts`, `TestInvCypherLogKeyReadsLinkedPaymentsOnly`, `TestInvLinkRulesNeverOverrideAPerson`, `without_cypherlog_everything_else_works`, `a_payment_has_one_business_and_one_project` (links) | Passing (22 Dec 2026) |
| F20 | `a_linked_wallet_follows_nomoxcel_and_counts_once`, `the_last_total_stays_when_nomoxcel_is_away`, `a_shared_wallet_shows_shared_coins_only`, `a_failed_link_or_reading_changes_nothing` (nomoxcel) | Passing (24 Dec 2026) |
| F21 | `an_agent_enters_a_bill_and_a_person_adds_it`, `a_bill_the_agent_cant_find_waits_for_the_person`, `the_bill_follows_its_newest_statement_until_it_is_paid`, `a_statement_entered_after_it_was_paid_is_paid`, `the_charge_for_a_statement_marks_it_paid`, `TestInvStatementsStayWithTheirDraft` (statements) | Passing (29 Dec 2026) |

Tests are in `server/tests/<file>.rs`. Rules not listed have no FiatLife test yet.
