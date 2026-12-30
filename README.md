# FiatLife

Your household's bills, pay, budget, debt, goals, bank accounts, bitcoin and net worth, kept on your own [StartOS](https://start9.com) server. There is a web app, laid out for a computer, and an Android app. Both read and write the same records on that server, and nobody else holds your data.

## Install

**[Latest release](https://github.com/homebrew-gh/fiatlife/releases/latest)**

| For | File |
|-----|------|
| Start9 server (x86_64) | `fiatlife_x86_64.s9pk`, through StartOS → Sideload |
| Start9 server (aarch64) | `fiatlife_aarch64.s9pk` |
| Android 8 or newer | `fiatlife-v*.apk` |

Set up the server first: [`packages/start9/instructions.md`](packages/start9/instructions.md) covers the certificate, the first account, inviting a second person and coming from 0.4. In the Android app, scan the QR code StartOS shows next to FiatLife's address (or type the address) and sign in.

You sign in with a username and password. A Nostr key works too, if you link one: through a browser extension or a signer link on the web, and through Amber or a signer link on Android.

## What it does

- **Paycheck:** take-home pay from hourly or salaried pay, with federal, state and local tax, FICA, deductions, direct deposits and a log of real paychecks.
- **Bills:** what is due and when, payments, statements (which an agent you give a key can fill in for you to check), company history, and bills someone else covers in full or in part.
- **Spending and budget:** bank transactions through SimpleFIN, sorted by rules, by hand or by an agent you give a key, against one household budget.
- **Accounts and debt:** bank accounts, cash, bitcoin, cards and loans, with a payoff planner and net worth over time.
- **Goals:** targets, progress and what to set aside each month.
- **Households:** bills are shared; other records can be shared or private.

On Android, the app keeps a copy for reading offline, queues edits until the server can be reached, and shows bill reminders.

## In this repository

| Path | What it is |
|------|------------|
| `server/` | The server: Rust on the shared `homebrew-server` crate, with SQLite |
| `apps/web/web/` | The web app: React, TypeScript, Vite, Tailwind |
| `app/` | The Android app: Kotlin, Jetpack Compose |
| `packages/start9/` | The StartOS package |
| `docs/` | Design notes, the release guide and the API ([`openapi.json`](docs/openapi.json)) |

[`SCHEMA.md`](SCHEMA.md) describes the data, and [`INVARIANTS.md`](INVARIANTS.md) the rules the tests hold it to.

## Build and test

```bash
# Server (rust-toolchain.toml pins the version). The web and Android tests run against this build.
cd server && cargo build --locked && cargo test --locked

# Web app
cd apps/web/web && npm ci && npm run build && npm test

# Android (JDK 17; local.properties points at the SDK)
./gradlew assembleDebug :app:testDebugUnitTest
```

The package is built from [`packages/start9`](packages/start9/README.md), and releases from [`docs/RELEASE_GUIDE.md`](docs/RELEASE_GUIDE.md).

## Before 2.0

Versions up to 0.4 (web) and 1.x (Android) kept everything as encrypted events on a Nostr relay. That code is gone from this branch and stays in the Git history. The importer for a 0.4 export is still here. [`NIP.md`](NIP.md) and [`docs/EXPORT_FORMAT.md`](docs/EXPORT_FORMAT.md) record the old formats.

## Part of the homebrew suite

This app is one of a set of self-hosted apps. The suite-level plan lives in [homebrew-suite](https://github.com/homebrew-gh/homebrew-suite) (`PLAN.md`).

## License

[MIT](LICENSE)
