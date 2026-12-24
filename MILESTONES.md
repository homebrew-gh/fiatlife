# Milestones and their bars

Each milestone closes against the bar written here **before work on it starts**. Only Sam marks a
milestone complete; until then a finished milestone stays **In review**. A bar changes only in
writing, in this file, with the reason, before the work it covers.

Order and scope come from Sam's rework brief (20 Dec 2026) and `homebrew-transition/PLAN.md` step 5
(FiatLife moved first, 20 Dec 2026). Rule names (`B1`, `F3`) are in [`INVARIANTS.md`](INVARIANTS.md),
section numbers in [`SCHEMA.md`](SCHEMA.md), Sam's decisions (`Q1`) in SCHEMA §11.

| # | Milestone | Where | State |
|---|---|---|---|
| M0 | Spec | this repo | Complete (confirmed by Sam, 21 Dec 2026) |
| M1 | Server core on the shared crate | `server/` + crate changes (PROPOSALS F1–F4, F12) | Complete (closed by Sam, 21 Dec 2026) |
| M2 | Importer, on synthetic exports | `server/` | Complete (closed by Sam, 21 Dec 2026) |
| M3 | Sam's real import | Sam's machine, then the box | In progress (21 Dec 2026) |
| M4 | Integrations: SimpleFIN, BTC price, bill-due notices | `server/` | Complete (closed by Sam, 21 Dec 2026) |
| M5 | Web app on the server | `apps/web/web` | Complete (closed by Sam, 21 Dec 2026); see [`docs/M5_REVIEW.md`](docs/M5_REVIEW.md) |
| M6 | Android app on the server | `app/` | Not started; after M7 (Q2) |
| M7 | Start9 package and switch-over | `packages/start9/` | In progress (21 Dec 2026): built and tested off the box; not installed yet |
| M8 | Cards and links across apps | `server/` (+ peers) | Not started; unblocks CypherLog M5 and PLAN's thin slice |

Every milestone's bar also includes: `cargo test` and `cargo clippy -- -D warnings` pass in
`server/` (for anything touching Rust), `npm run build` and the web tests pass (for anything touching
the web app), `./gradlew :app:testDebugUnitTest` passes (for anything touching Android), no test
from an earlier milestone was weakened, skipped or deleted, each new test was seen to fail before
the code that makes it pass, the report gives exact pass and fail counts, and the specs changed in
the same commits as the code that needed them. No test, fixture or log holds Sam's real data.
`apps/web/server`, the Android app's relay code and the relays themselves are untouched until M7
says otherwise.

## M0. Spec

**Bar:**
- `SCHEMA.md`, `INVARIANTS.md`, this file and `PROPOSALS.md` exist and agree with each other and
  with BACKEND.md, homebrew-server's `SPEC.md` and `docs/EXPORT_FORMAT.md`, or say where and why
  they differ.
- Every record type in today's export (EF types: `bill`, `biller`, `credit`, `settings/bank`,
  `btc`, `cash`, `goal`, `budget`, `salary`, `settings/app`, `settings/simplefin`,
  `cypherlog_subscription`, `subscription_legacy`, `cypherlog_deleted`) has a mapping in SCHEMA §8.4,
  or the spec says why not.
- The questions in SCHEMA §11 are answered by Sam, and the proposals in `PROPOSALS.md` accepted,
  changed or withdrawn by Sam. Proposals to the shared crate (F1–F4) and to BACKEND/PLAN (F2, F6,
  F8, F9) are carried to `homebrew-server` and `homebrew-transition` by Sam's decision, since both are
  read-only from here.
- Sam has reviewed it. No server code was written.

## M1. Server core on the shared crate

**Bar:**
- `server/` builds one binary, `fiatlife`, on `homebrew-server` at a pinned
  revision, with every command in B §13 plus `import`.
- The crate changes FiatLife needs (PROPOSALS F1–F4, as accepted) are made in `homebrew-server`
  first, with their own tests there, and FiatLife pins the revision that has them. Nothing in the
  crate names FiatLife (its `no_app_names` test).
- Every table in SCHEMA §2 exists in migrations; every route in §3 is served and listed in
  `docs/openapi.json`; the drift test passes.
- Every record type has create, list (with its filters and paging), read, edit with
  `expected_version` (`409` on a clash), soft and hard delete, restore, files where §2 says, links,
  drafts (create, edit, link; Approve runs the direct route's checks) and a card (§4).
- `POST …/bills/{id}/pay`, `/bills/due`, `/net-worth` and `/companies/{id}/history` answer from
  visible records only.
- The bill schedule and net worth pass the shared vectors (`docs/vectors/`), in Rust. (The web and
  Android suites reading the same files moved to M5 and M6, agreed with Sam on 21 Dec 2026: the old
  apps stay untouched until the import is verified.) Where today's web and
  Android code disagree with each other on a vector, the disagreement is reported to Sam and the
  vector waits for Sam's ruling; it is not quietly picked.
- The MCP tools in SCHEMA §5 work over stdio and `/mcp`, each through its route with the agent's
  token.
- `bill_due_scan` and `bill_due` notices work against a fake clock.
- Two-person households (SCHEMA §1.6, PROPOSALS F11): the `owner` filter, `by_person`
  breakdowns, bills always shared with a person tag and coverage, `joint` and `POST …/share` work, tested with two members and both import paths.
- Rules **B1, B2, B4–B7, B11, B13, B16, B17, B19** and **F9, F10, F11, F12, F14, F15** each have a
  passing test; the B1 sweep covers all 12 record types and every route.
- A fresh database, and one with a generated household of at least 2,000 records across all types,
  both pass `fiatlife check`.

## M2. Importer, on synthetic exports

**Bar:**
- `POST …/import/export-zip` and `fiatlife import` implement SCHEMA §8 for every EF type, with dry
  run, the report (§8.6) and `import_runs`/`import_items` (§8.9).
- `ExportZipBuilder`, the golden zip made by today's exporter, and the large generated export exist
  as INVARIANTS "Test data" says, built from synthetic data only.
- Rules **F1–F8** and **B3, B4, B5, B11, B14, B18** (the importer's parts) each have a passing test,
  including:
  - the counts match the manifest and the generator, type by type and table by table (F1);
  - a second run of the same zip, a run after edits, and a run of a newer export create nothing new
    and overwrite nothing (F2);
  - every live payload round-trips, every file reference is kept, every refused record is listed
    (F3);
  - tombstones and CypherLog-deleted subscriptions never become rows (F4);
  - every bad-zip case writes nothing (F5);
  - the SimpleFIN access URL is found nowhere but its sealed row (F6);
  - the kill loop includes import runs and never leaves one half-written (B18).
- The report for the golden zip is shown to Sam, so Sam can see what the real one will look like before
  M3.

## M3. Sam's real import

Sam runs it; the implementer prepares the steps and reads only the report Sam chooses to share.

**Bar:**
- Sam has a written checklist (`docs/IMPORT_CHECKLIST.md`) for a dry run and a real run on Sam's own
  machine against a scratch data folder, then on the box with M7's package, which replaces the old
  application (Q1): the real run on the box is the first thing done after installing it.
- The dry run of Sam's zip reports: per type, outcomes that add up to the manifest's `records`;
  `expected_in_app` equal to the counts the old app shows (Sam compares; for Sam's zip today: 62
  events, 0 failures, 0 Blossom files); the SimpleFIN secret `stored`; and nothing under
  `refused_*` that Sam hasn't accepted.
- The real run matches the dry run's report exactly, and a second real run reports
  `already_present` for everything.
- Sam spot-checks records in the app (web from M5, or the API before that) and confirms the import
  is verified. Only then does M7's switch-over become possible.
- The relays, the old app and the old server are untouched throughout.

## M4. Integrations: SimpleFIN, BTC price, bill-due notices

**Bar:**
- SimpleFIN connect (claim on the server), sync (scheduled every 6 hours and on demand), account
  list and disconnect work against a fake SimpleFIN bridge, with the imported credential as well as
  a new one.
- Rules **F6** (routes, job, logs), **F13**, **B8** (disconnect step-up), **B13** (job writes) and
  **B14** (outbound) pass for these paths.
- BTC price follows today's order (own mempool when allowlisted, then mempool.space, then Coinbase)
  against fakes, and `net-worth` uses it.
- `bill_due` and `simplefin_failed` reach a test channel of each kind once, with no record content
  (F12).

## M5. Web app on the server

**Bar:**
- Every screen of `apps/web/web` that reads or writes FiatLife data does it through `/api/v1`. The
  relay, NIP-44, outbox and Blossom calls are switched off but left in the codebase until Sam says
  to remove them (M7).
- Sign-in works with NIP-07 and NIP-46, and with a password for a household member without Nostr.
  The setup and unlock screens for the sealed key are gone from the new build.
- Money crosses the API as strings; the web domain math (`src/lib`) is unchanged apart from that
  mapping, and its tests pass. They include the shared vectors (`docs/vectors/`, F10), so month ends
  and weekly and every-few-months bills with no start date follow Sam's rulings (SCHEMA §6.1).
- Bills from CypherLog show as ordinary bills; the CypherLog-specific write path is gone.
- The import screen (upload a zip, dry run, read the report, run) exists for the household owner.
- With F11: a Mine / Theirs / Combined switch on the dashboard, net worth, bills and paycheck
  screens, inviting a second person, and sharing records in bulk.
- A manual checklist (in the milestone's review file) is walked in a browser against a server
  holding a generated household.

## M6. Android app on the server

Status: in review ([`docs/M6_REVIEW.md`](docs/M6_REVIEW.md)). Sam asked for it to start before the switch-over (21 Dec 2026). Left: the walk on a real phone against the box.

Sam decided (Q2): Android moves in this rework, after the import and switch-over (M7). Work runs
in the order M1, M2, M3, M4, M5, M7, M6; the numbers are kept so references don't shift.

**Bar:**
- Every screen that reads or writes FiatLife data does it through the server; Room becomes a cache
  of the server, kept current from the change feed (B §7).
- Edits made offline are sent with `expected_version` when the phone reconnects; a clash shows both
  versions and loses nothing. Offline creates use `external_id = "client:<uuid>"`.
- Sign-in works with Amber (NIP-55) and NIP-46, and with a password. The in-app key (`LocalSigner`)
  is no longer needed for data.
- The Android app asks for the server's address at first run (as CypherLog's does).
- **The app trusts the box's own certificate** (Sam, 21 Dec 2026; CypherLog missed this at first). A
  StartOS box signs its HTTPS with its own root CA, and Android apps ignore a CA the person installed
  unless the app opts in. The app ships a `network_security_config` that trusts `system` and `user`
  CAs, with cleartext off. Every connection goes through it: records, files, sign-in and background
  workers. With the CA not installed, the address screen says that, with the steps, instead of a bare
  connection error. Walked on a real phone at the box's `.local` address and its LAN IP.
- Android's SimpleFIN worker is switched off in favour of the server's (M4). Bill reminders stay on
  the phone, which asks the server what changed before each check (Sam, 21 Dec 2026); the relay code is switched off but left until Sam says to remove it.
- `./gradlew :app:testDebugUnitTest` passes, including the shared vectors (F10); the debug build
  installs and a manual checklist is walked on a real device.

## M7. Start9 package and switch-over

**Bar:**
- `make x86-import` builds a `.s9pk` (next version after 0.4.0:19) that runs `fiatlife serve` and
  serves the web app, with the data folder on the package volume and StartOS backups covering it.
  The image is built from a new Dockerfile on the crate's pinned toolchain, not
  `apps/web/Dockerfile`.
- **The package answers at every address StartOS gives it** (Sam, 21 Dec 2026; CypherLog P8): `.local`,
  each LAN IP, StartTunnel or a domain, and Tor. The package reads them all from StartOS, passes them
  in `FIATLIFE_ALSO_URLS`, and restarts the server when they change; nobody types one in. An action
  picks only which address invitation and reset links use. Checked by signing in and saving a change
  at each address the box lists, not just by loading the page.
- The install notes say how to trust the box's root CA on a phone and a computer. Until M6 the phone
  uses the web app in its browser, which needs it too.
- Installing over 0.4.0:19 replaces the old application (Q1). The new server never reads the old
  `state.json`; the upgrade removes it, with the sealed `nsec` and relay settings (Q3), only after
  Sam has confirmed the key is also held in a signer (a checklist step, not code). The export
  zip Sam keeps is the copy of the relay data.
- The bootstrap action gives the first admin a way in without a shell; an import action or the web
  import screen runs the importer on the box.
- No relay dependency; Mempool and Maple stay optional dependencies.
- The package and the web app have no relay code paths left in use; `FL_INSECURE_RELAY_TLS` and the
  relay settings are gone. The old Android app isn't used for new entries until M6 replaces it. Nothing is deleted from any relay.
- StartOS backup and restore are run against the image, and a restore makes clients resync (B17 on
  the package).

**Where it stands (21 Dec 2026).** The package is built as `2.0.0:0`, and `packages/start9/scripts/test-image.sh`
runs its image on made-up data: sign-in and a saved change at five kinds of address, the import, the
Mempool price, backup, restore with a resync, account reset, and 0.4's files left alone. Removing 0.4's
`state.json` and `cookie.key` is the **Remove Old Key** action, which Sam runs after confirming the key
is in a signer. Releases come from one hand-started GitHub workflow (`docs/RELEASE_GUIDE.md`).
Left, all on the box: installing over 0.4.0:19, the actions run from StartOS, each address it lists
(Tor in Tor Browser included), a StartOS backup and restore, and M3's real import. `apps/web/server` and
the relay code in both apps were deleted on 22 Dec 2026, when Sam asked for it.

## M8. Cards and links across apps

**Bar:**
- FiatLife's cards (SCHEMA §4) are served for every type, and `POST /cards` batches them; hidden
  and missing are identical (B1).
- A CypherLog item links a FiatLife bill (relation `bill`) and shows its card through CypherLog's
  `GET /peer-cards` with a `peer_app` token Sam granted in FiatLife; FiatLife shows the backlink.
- First step (Sam, 22 Dec 2026): a payment links to a CypherLog business or project (SCHEMA §2.19), and
  CypherLog's page shows it. Built; the bar for it is a real payment linked on Sam's server. A home
  project's budget stays in CypherLog (PROPOSALS F9).
- Bitcoin wallets that follow NoMoXcel's totals (Sam, 24 Dec 2026; SCHEMA §2.20). Built; the bar for it is
  each wallet on Sam's server showing NoMoXcel's own figure, and keeping it while NoMoXcel is stopped.
- The interop conformance test (`homebrew-transition/conformance/`) passes, if it exists by then;
  if not, the TimeStamp-format card checks pass and the gap is noted.
