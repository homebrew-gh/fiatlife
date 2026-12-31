# FiatLife

Privacy-first personal finance app (paycheck/tax calculator, bills, goals, budgets, credit/debt, bank accounts, bitcoin wallets, net worth, SimpleFIN balance sync). All data lives on the household's own FiatLife server (`server/`, SQLite), usually on StartOS. Part of the "homebrew" suite of self-hosted apps (CypherLog, NoMoXcel, …).

There are **two clients over the same server**, and they must stay compatible:

- **Android app** (`app/`) — Kotlin; keeps a cache and an offline queue (`data/server/`).
- **Web app** (`apps/web/web/`) — React SPA, served by the server.

Up to 0.4 (web) and 1.x (Android) the data was on a Nostr relay. That code is gone; what is left of Nostr is signing in with a key (and invitations by npub), and the importer for a 0.4 export (`server/src/import/`), which checks signatures.

## Layout

```
app/                      Android app (only Gradle module; settings.gradle.kts includes :app)
  src/main/java/com/fiatlife/app/
    data/server/          FiatLife server client: ServerSession (sign-in), RecordStore (cache + offline queue), Syncer, RecordMap (JSON mapping)
    data/notification|repository|security
    data/nostr/           Signing in with a Nostr key: Amber (NIP-55) or a signer link (NIP-46)
    di/                   Hilt modules (AppModule, ServerModule)
    domain/model/         Domain models + pure business logic (tax math, net worth, SimpleFIN…)
    ui/components|navigation|screens|theme|viewmodel
  src/test/               JVM unit tests; data/server tests run a real server (cargo build --locked in server/ first)
apps/web/web/             React 18 + Vite + TypeScript + Tailwind SPA (src/lib = domain logic, src/routes, src/components)
server/                   Rust server on the shared homebrew-server crate (SCHEMA.md, INVARIANTS.md)
packages/start9/          StartOS 0.4.x package (TypeScript start-sdk in startos/, Makefile → .s9pk)
docs/                     Design/plan docs (sync reliability, credit-card bill logic, CypherLog interop, ingestion plan…)
NIP.md                    The relay versions' data format, kept as a record (with docs/EXPORT_FORMAT.md)
gradle/libs.versions.toml Version catalog for all Android deps
```

## Commands

Android (JDK 17; `local.properties` points at the SDK):

```bash
./gradlew assembleDebug              # debug APK (applicationId com.fiatlife.app.debug)
./gradlew :app:testDebugUnitTest     # unit tests — what CI runs
./gradlew :app:testDebugUnitTest --tests 'com.fiatlife.app.domain.model.NetWorthTest'
./gradlew lintDebug                  # Android lint (no ktlint/detekt configured)
./gradlew installDebug
```

Releases (StartOS package + signed APK) are built on GitHub by the hand-started **Release** workflow; see `docs/RELEASE_GUIDE.md`. A local `assembleRelease` signs with `SIGNING_STORE_FILE` etc., and falls back to the debug keystore.

Web (`apps/web/web`): `npm ci`, `npm run dev`, `npm run typecheck`, `npm run build` (`tsc -b && vite build`). `npm test` runs the web tests against a real server (first `cargo build --locked` in `server/`).

Server (`server/`): `cargo build --locked`, `cargo test --locked`, `cargo clippy --locked --all-targets --all-features -- -D warnings` (CI runs the last two).

Start9 (`packages/start9`): `npm ci && make x86-import` → `fiatlife_x86_64.s9pk` (`make arm-import` for aarch64; `make verify`). See its README for prereqs. Package version lives in `startos/versions/` and `startos/manifest/`.

## Architecture & conventions (Android)

- **MVVM + clean-ish layering**: Compose screens → Hilt `@HiltViewModel`s (`ui/viewmodel`) → `@Singleton` repositories (`data/repository`) → `RecordStore` + `Syncer` (`data/server`). Business logic belongs in `domain/model` as pure Kotlin so it's unit-testable.
- **DI**: Hilt everywhere (`@Inject constructor`, modules in `di/`). WorkManager workers use `androidx.hilt.work` (`BillReminderWorker`, which syncs before it picks the day's reminders).
- **Databases**: `fiatlife_server.db` (`ServerDatabase`) is a cache of the server. The relay app's `fiatlife_db` file and its keys in the `fiatlife_prefs` DataStore may still be on a phone. Never clear them: a pasted key there may be someone's only copy.
- **Repositories (2.0.0)**: save = `RecordStore.save(type, value)`, which writes the phone's copy and queues the edit; `Syncer` sends it with `expected_version` and reads the change feed. A clash waits on the Review screen (`StuckScreen`). New fields go in `RecordMap`.
- **Bank transactions**: not records, so not in the change feed. `BankFeed` fetches this month's and last month's after a sync, keeps them in a file for reading offline, and sends each sorting straight to the server (no offline queue). Logic shared with web `lib/transactions.ts` is in `domain/model/Transactions.kt`.
- **Bills paid from charges**: a person's yes teaches the server which merchant pays a bill, and later charges mark it paid (SCHEMA §2.18). All of it is in server `transactions.rs` (`mark_paid`, `tie`, `untie`); the clients only show, confirm and undo.
- **CypherLog links**: a payment's business and project (SCHEMA §2.19) live here; the names come from CypherLog through the server. Server `links.rs`, web `lib/cypherlog.ts`, Android `BankFeed.link`. Connecting the two apps is done in the web app.
- **Paychecks from an agent**: an agent fills one in over MCP (`submit_paycheck`, SCHEMA §2.21) as a draft with its paystub; the person logs it from the web app's "Paychecks to review" (`lib/paycheckDrafts.ts`). Server `paystubs.rs`. Android has no review list.
- **Bonus checks**: a bonus paid on its own check (SCHEMA §2.12) counts in totals, taxes and the W-2 match, and in nothing read from regular pay (raises, missing paydays, expected withholding and overtime). Marked, or every earnings line says bonus: `isBonusCheck` in both apps, `paystubs::is_bonus` on the server.
- **Bill statements from an agent**: what a utility's bill came to each time (`submit_bill_statement`, SCHEMA §2.22), added from the web app's "Statements to review" (`lib/billStatements.ts`). The server puts the bill on the newest one's amount and date through `renewal_date`, so the due-date rules in all three places needed no change. Server `statements.rs`. Android has no review list. Usage belongs in CypherLog.
- **Where paychecks go** (SCHEMA §2.12): each paycheck keeps its deposits, starting from the usual split in the pay setup. They count as saved in the budget and stay out of the checking forecast, and never change a balance: bank sync and NoMoXcel own those. An empty list means not recorded. Web `lib/deposits.ts` and `components/paycheck/DepositSplit.tsx`, Android `Deposits.kt` (one in `domain/model`, one in `ui/screens/salary`).
- **Finishing a year**: from January the Paycheck page asks to finish the last one: log every payday, match the W-2, add the tax return, close (SCHEMA §2.23). Closed years are on the paycheck settings and the server refuses changes to their paychecks. W-2s and returns are deliberately not records, so agents, search and the change feed never see them. Server `taxes.rs`, web `lib/taxYears.ts`. Android can close and reopen; the W-2 and return are web only.
- **Tax figures by year** (SCHEMA §2.24): the ones built into `lib/tax.ts` and `TaxConfig.kt` are a fallback; those saved on the server come first, part by part. An agent proposes them (`submit_tax_figures`) and a person uses them from the Paycheck page. Server `figures.rs`, web `lib/taxFigures.ts` and `components/paycheck/TaxFigures.tsx`, Android `TaxFiguresMap.kt` (read only). Both apps hold them in one place the calculators read (`setSavedFigures`, `FederalTaxTables.setSaved`), so clear it in tests.
- **Trying a paycheck**: What if (web `lib/payModel.ts`) and the Model tab (Android `PayTrial.kt`) work on a copy; Android saves it only through "Save to pay setup". A federal rate typed from a paystub is an average for the usual pay, so pass that pay as `usual` to the calculator whenever working out a different paycheck: the difference is taxed by the brackets. Pennsylvania taxes pre-tax 401(k) money.
- **NoMoXcel wallets**: a bitcoin wallet can take its sats from a NoMoXcel wallet (SCHEMA §2.20). The server writes them into the wallet (`nomoxcel.rs`); both clients show where they came from, and linking is done in the web app (`lib/nomoxcel.ts`).
- **First-time setup**: a new StartOS install asks for the first account (`askForFirstAccount`; never on an update or restore). Web: the Getting started card (`lib/gettingStarted.ts`) starts only once every list has loaded and is empty, so a household in use never sees it. Password first; Nostr is an optional second way in and never part of setup. Android: `SignInViewModel`'s steps (welcome, scan or type, agree to the address, sign in). A new address always drops the saved sign-in, and `OtherPersonsChanges` asks before someone else's unsent edits are dropped. Empty screens use `EmptyScreen`, which says nothing is there only after the server has answered once.
- **UI**: Jetpack Compose + Material 3, strong skipping enabled. Plain cards are `AppCard`/`SectionCard`; `primaryContainer` cards are for the one figure a screen leads with. Navigation via `navigation-compose` (`ui/navigation`).

## Gotchas

- **Android ↔ web parity**: domain logic (paycheck/tax tables, net worth, bill schedules, debt payoff) is implemented twice — Kotlin `domain/model` and TS `apps/web/web/src/lib`. A change to one usually needs the same change in the other, and both read and write the same server records (`SCHEMA.md`, `docs/openapi.json`).
- **Addresses in the web app**: screens still name records by the relay era's addresses (`fiatlife/bill/<id>`); `lib/server/records.ts` maps them to server types.
- **Layouts differ on purpose**: the web app is laid out for a wide window (side menu from 1024px, panels on a grid, charts in `components/charts`), and folds down to one column with tabs. Android keeps its own simpler screens.
- Money/finance math: tax tables are per-year, and no new version is needed for a new year; be careful with date math (paydays are DST-safe — keep it that way).
- Built artifacts (`*.apk`, `*.s9pk`) sit in the tree but are gitignored; don't commit them.
- Commit messages: short imperative summary, often prefixed by area (`Android:`, `Start9:`, `CI:`, `docs:`).
