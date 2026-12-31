# FiatLife server: specification and schema

Status: **schema approved by Sam, 21 Dec 2026.** Built so far: the server core (M1), the importer (M2) and the integrations (M4). Milestone bars are in [`MILESTONES.md`](MILESTONES.md), the rules that must
stay true in [`INVARIANTS.md`](INVARIANTS.md), and anything that changes or extends a shared
mechanism (BACKEND.md, the shared crate, PLAN.md, the export format) in
[`PROPOSALS.md`](PROPOSALS.md). Sam's answers to the open questions are in [§11](#11-decisions-answered-by-sam-20-dec-2026).

**What this file is.** FiatLife's own part of the backend. Everything every app's server has (data
folder, accounts, households, sign-in, tokens, the change feed, drafts, secrets, jobs, outbound
requests, notifications, backups, migrations, MCP plumbing) is specified in
`homebrew-transition/BACKEND.md` and built once in the shared crate (`~/Projects/homebrew-server`,
its `SPEC.md`). This file adds what BACKEND §18 says each app adds: its tables, routes and MCP
tools, cards, jobs and notification events, its import mapping, and anything it does differently
(with the reason). It follows the structure of CypherLog's `SCHEMA.md`, the first rework done this
way.

"Must" and "should" mean what they mean in BACKEND.md. "B §" points at BACKEND.md, "HS §" at
homebrew-server's `SPEC.md`, "CL §" at CypherLog's `SCHEMA.md`, "EF" at
[`docs/EXPORT_FORMAT.md`](docs/EXPORT_FORMAT.md).

---

## 0. Ground rules

1. **The database is the record** (B §2, first column). `fiatlife.db` and `files/` are the true
   copy. The nightly copy, the off-box copy and the restore drill are part of the app.
2. **One home per fact** (PLAN). FiatLife owns income (paycheck settings, raises, logged
   paychecks), bills (including the subscriptions CypherLog used to publish, PLAN's open decision
   and CL §2.11), companies (payees), credit cards and loans, bank accounts, bitcoin wallets,
   physical cash, goals and the monthly budget. Other apps link to these records; FiatLife never
   keeps a copy of theirs.
3. **The server holds no `nsec` and never uses relays for data.** People sign in with their signer
   or a password (B §5). The server never reads, publishes or deletes a relay event. Its only
   Nostr traffic is NIP-17 notifications from its own key (B §10).
4. **Moving off relays is a one-time import of an export zip** ([§8](#8-the-importer)). The zip is
   what the current app's **Export everything** makes (EF, format 1). The current server decrypted
   it while it still held the key, so the new server never needs the key. The relays, the current
   app and the current server (`apps/web/server`) stay untouched until Sam says the import is
   verified.
5. **Money is exact.** Amounts are stored and summed as decimal strings, never as floating point
   (§1.2). Today's clients use `Double`; the conversion happens once, at import, and at each
   client's API layer.
6. **The domain math stays where it is, with one exception.** Paycheck and tax math, the debt
   planner, the mortgage schedule and budget actuals stay in the two clients (`apps/web/web/src/lib`
   and Android `domain/model`). The server computes only what it must compute without a client:
   bill due dates (for `bill_due` notices and cards, §6), net worth (for the card and MCP, §3.2) and
   the SimpleFIN balance update (§6). The bill schedule becomes a third implementation, so all three
   are held to one set of test vectors (PROPOSALS F5, INVARIANTS F10).

## 1. Records: what FiatLife adds to every row

### 1.1 The common columns

Every table in §2 starts with exactly B §4's columns plus the crate's `creator_user_id` (CypherLog
P7, accepted 20 Dec 2026), written below as `-- RECORD COLUMNS`:

```sql
  id               TEXT PRIMARY KEY,   -- UUIDv7, assigned by the server
  household_id     TEXT NOT NULL REFERENCES households(id) ON DELETE CASCADE,
  owner_user_id    TEXT NOT NULL REFERENCES users(id),
  visibility       TEXT NOT NULL CHECK (visibility IN ('private', 'household')),
  version          INTEGER NOT NULL DEFAULT 1,
  change_seq       INTEGER NOT NULL,
  created_utc      TEXT NOT NULL,
  updated_utc      TEXT NOT NULL,
  deleted_utc      TEXT,
  created_by       TEXT NOT NULL,      -- 'user:<id>', 'agent:<token id>', 'importer:nostr', 'job:<kind>' (F2)
  updated_by       TEXT NOT NULL,
  external_id      TEXT,               -- 'nostr:<event id>[/<part>]' (§8.4), 'client:<uuid>'
  extensions_json  TEXT NOT NULL DEFAULT '{}',
  creator_user_id  TEXT NOT NULL REFERENCES users(id)
```

and each table has the crate's three indexes:

```sql
CREATE UNIQUE INDEX idx_<table>_external_id ON <table> (household_id, creator_user_id, external_id)
  WHERE external_id IS NOT NULL AND deleted_utc IS NULL;
CREATE UNIQUE INDEX idx_<table>_change_seq ON <table> (change_seq);
CREATE INDEX idx_<table>_list ON <table> (household_id, deleted_utc, created_utc DESC, id DESC);
```

### 1.2 Value formats

| Kind of value | Stored as | Notes |
|---|---|---|
| Money (USD) | `TEXT`, crate `Kind::Money` | Plain decimal, `^-?[0-9]{1,15}(\.[0-9]{1,8})?$`. FiatLife is USD-only today, so tables have no `currency` column; a second currency is a future proposal |
| Bitcoin | `INTEGER` sats | As today (`BitcoinWallet.sats`) |
| Rate or percentage | `REAL` | APR, overtime multiplier, tax-rate overrides, percentage deductions. Not money, never summed as money |
| Hours | `REAL` | Standard and overtime hours |
| Calendar date | `TEXT` `YYYY-MM-DD` | Due, pay, renewal, target and effective dates. Today these are local-midnight epoch ms; see §8.5 T2 |
| Instant | `TEXT` ISO 8601 UTC with `Z`, millisecond precision | Balance as-of times, cancellation time, statement added time. Crate `Kind::Timestamp` (PROPOSALS F4) |
| Day of month | `INTEGER` 1–31 | `due_day` |
| Enum | `TEXT` with a `CHECK` | Today's Kotlin enum names (`MONTHLY`, `CREDIT_CARD`), so the clients' values pass through unchanged |
| Yes/no | `INTEGER NOT NULL DEFAULT 0 CHECK (x IN (0, 1))` | |
| Short text | `TEXT`, at most 200 characters | Names, labels |
| Long text | `TEXT`, at most 20,000 characters | Notes |
| Structured lists | `<name>_json TEXT NOT NULL DEFAULT '[]'` | Edited as a whole with their record (deductions, paycheck line items, status history). Validated as JSON arrays of objects; fields inside are kept as sent |

### 1.3 References between records

FiatLife's records point at each other today by client-made UUIDs (`linkedBillId`,
`payFromBankAccountId`, …). On the server those become **reference columns** (crate `Kind::Ref`)
holding the target's server `id`:

| Column | On | Points at | Today's field |
|---|---|---|---|
| `company_id` | `bills` | `companies` | `Bill.linkedBillerId` |
| `credit_account_id` | `bills` | `credit_accounts` | `Bill.linkedCreditAccountId` |
| `pay_from_bank_account_id` | `bills` | `bank_accounts` | `Bill.payFromBankAccountId` |
| `pay_from_credit_account_id` | `bills` | `credit_accounts` | `Bill.payFromCreditAccountId` |
| `payment_bill_id`, `annual_fee_bill_id`, `property_tax_bill_id`, `home_insurance_bill_id`, `hoa_bill_id`, `pmi_bill_id` | `credit_accounts` | `bills` | `linkedBillId`, `annualFeeLinkedBillId`, `linkedPropertyTaxBillId`, `linkedHomeInsuranceBillId`, `linkedHoaBillId`, `linkedPmiBillId` |
| `linked_bill_id` | `companies` | `bills` | `Biller.linkedBillId` |

They are nullable placement columns, not parents (CL §1.3), and they follow CypherLog's one
audience rule: a `household` record may name only `household` records; a `private` record may name
its owner's own records and any `household` record. Anything else answers as a reference to a
missing record. Links to other apps' records (a CypherLog appliance) are rows in
the crate's `record_links` (§2.14).

**The one exception: a bill may name a private account, card or company** (Sam, 21 Dec 2026;
PROPOSALS F12). Bills are always shared (§1.6), so without it a bill couldn't be paid from an
account its owner keeps private. It covers exactly `bills.company_id`, `credit_account_id`,
`pay_from_bank_account_id` and `pay_from_credit_account_id`:

- Only someone who can see the target can set the reference; for anyone else, naming it answers as
  a missing record.
- A caller who can't see the target gets `{"private": true}` in place of the id, and the apps show
  "private account" (or "private company"). No id, name, type, balance or owner is sent. The same
  holds in the feed, drafts, search, cards, exports and MCP; `/links` leaves it out, and a list
  filter naming the target returns an empty list.
- Someone who can't see the target may still edit the bill's other fields; the reference stays as it
  was. They can't replace or clear it (`400 validation error: <field>`).
- The target may be made private while bills name it. Nothing on the bill changes; who sees the
  masked form does, so each such bill takes a fresh change number.

**Parents and children.** Three child types take their parent's owner and visibility, always, and
follow it through narrowing, soft delete, restore and hard delete (CL §1.3, the crate's
`child_of`):

| Child | Parent column | Parent |
|---|---|---|
| `bill_payments` | `bill_id` | `bills` |
| `pay_changes` | `paycheck_settings_id` | `paycheck_settings` |
| `paychecks` | `paycheck_settings_id` | `paycheck_settings` |

### 1.4 Who may change what

As CypherLog (CL §1.4, its P4): household records are shared work, so a spouse can mark the
household's electric bill paid. Recorded as PROPOSALS F7 so Sam can choose TimeStamp's stricter
"owner only" instead.

| Action | `private` record | `household` record |
|---|---|---|
| Read | Owner | Every member (and tokens allowing `household`) |
| Edit fields, add payments, files and links | Owner | Members with role `owner` or `contributor` |
| Soft delete, restore | Owner | Record owner, or a household `owner` |
| Change visibility, hard delete | Owner | Record owner |

A `reader` never writes; a token never does more than its maker; agents only draft (B §5, §8).

### 1.5 One per person, one per household

`paycheck_settings` and `monthly_budgets` are singletons today (`fiatlife/salary`,
`fiatlife/budget`): one per Nostr key. On the server each person has at most one live
`paycheck_settings` row per household, and the household has at most one live `monthly_budgets` row
(PROPOSALS F14):

```sql
CREATE UNIQUE INDEX idx_paycheck_settings_one ON paycheck_settings (household_id, owner_user_id)
  WHERE deleted_utc IS NULL;
CREATE UNIQUE INDEX idx_monthly_budgets_one ON monthly_budgets (household_id)
  WHERE deleted_utc IS NULL;
```

A second create is `409 {"error":"conflict"}`. For paycheck settings the key is the caller's own
`owner_user_id`, so the `409` never says anything about another person's records. The budget is always
`visibility = 'household'`, as bills are (`400 validation error: visibility` otherwise), so its `409`
tells a member nothing they can't already see.

### 1.6 Two-person households: mine, theirs and combined

Sam asked for this on 20 Dec 2026 (PROPOSALS F11). Most of it is already in the shared model; this
section says what FiatLife adds.

**What already works.** A household has members (crate `household_members`, invitation only). Every
record has one `owner_user_id` and a visibility. The second person gets their own account, signs
in with their own key or a password, and imports their own export zip if they have one (the
importer checks it is their key, §8.1). Each person has their own paycheck settings; the budget is the
household's (§1.5).

**The rule that makes the views honest.** Except for bills and the budget (below), a record's owner may keep it `private`. A record counts
toward the *combined* view only once its owner shares it (`visibility = 'household'`). So "combined"
always means "everything both of us chose to share", never a figure that includes something one
person can't see (B §16 rule 2). Separate views are just "records owned by one person".

**What FiatLife adds:**

- **An `owner` filter** on every list and on every derived route (§3.1, §3.2): `owner=me`,
  `owner=<user id>` or `owner=all` (the default: everything the caller can see). Asking for another
  member's records returns only what they shared; a user id outside the household returns an empty
  list, exactly as for a member with nothing shared.
- **`by_person` breakdowns** on `/net-worth` and `/bills/due`: the same sums
  split by owner, next to the combined total. Each part comes only from records the caller can see.
- **Bills are always shared** (Sam, 20 Dec 2026): a household can't understand its finances if
  some bills are missing from view. Every bill (and so every bill payment, its child) is
  `household`; creating or narrowing a bill to `private` is `400 validation error: visibility`, and
  the importer writes bills as `household` (as it does every record, Q5). In a one-person
  household this changes nothing; when a second person joins, they see every bill. A bill names
  whose it is with `person_user_id` (a household member; an untagged bill is its owner's: Sam, 21 Dec 2026), which is what
  `by_person` groups bills by; it says nothing about who may see it.
- **Bills someone else pays.** A bill can be marked as covered by someone outside the household
  (Sam's example: a son paying back the cost of his phone line). `coverage` is `none`, `full` or
  `partial`; `covered_amount` is the part covered when `partial`; `covered_by` is a free-text name
  ("Son"). Totals (`/bills/due` sums, `by_person`, budget actuals, the bill card's monthly figure)
  count what the household actually carries: the amount, less the covered part. The bill itself
  stays in every list, with its full amount, so nothing disappears.
- **Joint accounts.** A joint account still has one owner (the person who entered it) and is
  shared. A yes/no column `joint` on credit accounts, bank accounts, BTC wallets, cash and goals
  marks it as belonging to both: the `by_person` breakdown shows it under "joint" rather than under
  its owner, so a joint checking account isn't counted as one person's money. `joint` can only be
  set on a `household` record.
- **Sharing in bulk.** `POST /households/{slug}/share` (session, owner of the records) sets
  `visibility` on many of the caller's own records at once, by type or by list of ids, in one
  transaction. Sam's imported records arrive shared (Q5); a second person's import, or records made
  private later, can be shared this way without editing each one.
- **Combined paychecks, one budget.** Each person keeps their own paycheck settings and logged
  paychecks. The combined view sums take-home pay from the paychecks the other person shared.
  The household has one budget, which everyone sees and contributors edit (F14). It is measured
  against the take-home pay each person shares, with every bill in it, whichever view is chosen; the
  app names anyone whose pay isn't shared. Under `owner=` it lists as whoever made it.
- **Who may edit shared records** follows §1.4 (PROPOSALS F7): with "contributors may edit", either
  person can mark a shared bill paid; with "owner only", each person changes only their own.

## 2. Tables

Each section gives the table, its ref type and its route plural. All carry `-- RECORD COLUMNS`
(§1.1), and `credit_accounts`, `bank_accounts`, `btc_wallets`, `cash_holdings` and `goals` also
carry `joint INTEGER NOT NULL DEFAULT 0 CHECK (joint IN (0, 1))`, allowed only on a `household`
record (§1.6). Field names in the API are the column names; `*_json` columns appear without the suffix.
The last column of each table says which field of today's payload each column comes from; a
payload field not listed survives in `extensions_json` (B §4, INVARIANTS F3).

### 2.1 Companies — `fiatlife:company:<id>`, `/companies`

Today's billers (`fiatlife/biller/<id>`): the payees the Companies screen groups bills by.

```sql
CREATE TABLE companies (
  -- RECORD COLUMNS
  name             TEXT NOT NULL CHECK (length(trim(name)) BETWEEN 1 AND 200),   -- name
  normalized_name  TEXT NOT NULL,                  -- derived: trim, lower case, single spaces (normalizeCompanyName)
  linked_bill_id   TEXT REFERENCES bills(id),      -- linkedBillId
  is_archived      INTEGER NOT NULL DEFAULT 0 CHECK (is_archived IN (0, 1))   -- isArchived
);
CREATE UNIQUE INDEX idx_companies_name ON companies (household_id, owner_user_id, normalized_name)
  WHERE deleted_utc IS NULL;
```

`normalized_name` is derived by the server on every write; a client can't set it. Two live
companies of one owner can't share a normalized name (today's apps dedupe by it). If an export holds
two billers with the same normalized name, the importer keeps both and reports
`duplicate_company_name` (§8.6); the second one's `normalized_name` gets ` (2)` appended, so nothing
is dropped.

### 2.2 Bills — `fiatlife:bill:<id>`, `/bills`

Today's `fiatlife/bill/<id>`, plus CypherLog subscriptions (kind 37004 and the legacy
`subscription:<id>` events), which become ordinary bills (§8.7).

```sql
CREATE TABLE bills (
  -- RECORD COLUMNS
  name                        TEXT NOT NULL CHECK (length(trim(name)) BETWEEN 1 AND 200),  -- name
  amount                      TEXT NOT NULL,           -- amount (money)
  subcategory                 TEXT NOT NULL CHECK (subcategory IN (<the 38 BillSubcategory names>)),
                                                       -- subcategory, else derived from the old category
                                                       -- exactly as effectiveSubcategory() does today
  legacy_category             TEXT,                    -- category (deprecated BillCategory), kept as sent
  frequency                   TEXT NOT NULL DEFAULT 'MONTHLY' CHECK (frequency IN
                                ('WEEKLY','BIWEEKLY','MONTHLY','BIMONTHLY','QUARTERLY','SEMIANNUALLY','ANNUALLY')),
  due_day                     INTEGER NOT NULL DEFAULT 1 CHECK (due_day BETWEEN 1 AND 31),
  auto_pay                    INTEGER NOT NULL DEFAULT 0 CHECK (auto_pay IN (0, 1)),
  renewal_date                TEXT,                    -- renewalDateMillis (date)
  initial_purchase_date       TEXT,                    -- initialPurchaseDateMillis (date)
  recurrence_unit             TEXT CHECK (recurrence_unit IS NULL OR recurrence_unit IN ('DAY','WEEK','MONTH','YEAR')),
  recurrence_interval_count   INTEGER NOT NULL DEFAULT 1 CHECK (recurrence_interval_count >= 1),
  recurrence_timezone         TEXT,                    -- IANA zone, as sent
  is_recurring                INTEGER NOT NULL DEFAULT 1 CHECK (is_recurring IN (0, 1)),
  rate_valid_until            TEXT,                    -- rateValidUntilMillis (date)
  is_cancelled                INTEGER NOT NULL DEFAULT 0 CHECK (is_cancelled IN (0, 1)),
  cancelled_utc               TEXT,                    -- cancelledAt (instant)
  status_history_json         TEXT NOT NULL DEFAULT '[]',   -- statusHistory [{date, type, note}], dates as sent
  account_name                TEXT,                    -- accountName
  notes                       TEXT,                    -- notes
  is_paid                     INTEGER NOT NULL DEFAULT 0 CHECK (is_paid IN (0, 1)),
  last_paid_date              TEXT,                    -- lastPaidDate (date)
  credit_card_details_json    TEXT,                    -- creditCardDetails (legacy embedded card), object or NULL
  company_id                  TEXT REFERENCES companies(id),        -- linkedBillerId
  biller_name                 TEXT,                    -- billerName (free-text payee when no company)
  credit_account_id           TEXT REFERENCES credit_accounts(id),  -- linkedCreditAccountId
  pay_from_bank_account_id    TEXT REFERENCES bank_accounts(id),
  pay_from_credit_account_id  TEXT REFERENCES credit_accounts(id),
  origin                      TEXT NOT NULL DEFAULT 'fiatlife' CHECK (origin IN ('fiatlife', 'cypherlog')),
  person_user_id              TEXT REFERENCES users(id),   -- whose bill (§1.6); NULL = its owner's
  coverage                    TEXT NOT NULL DEFAULT 'none' CHECK (coverage IN ('none', 'full', 'partial')),
  covered_amount              TEXT,                    -- money; required when coverage = 'partial', NULL otherwise
  covered_by                  TEXT,                    -- who pays it ("Son"); free text, at most 200 characters
  next_due_date               TEXT                     -- derived by the server (§6.1); clients can't set it
);
CREATE INDEX idx_bills_due ON bills (household_id, next_due_date) WHERE deleted_utc IS NULL;
-- Bills are always shared (§1.6), and a partial coverage names its amount.
-- (Enforced as CHECKs: visibility = 'household'; (coverage = 'partial') = (covered_amount IS NOT NULL).)
```

- **`person_user_id`** must name a member of the bill's household; a member who leaves makes it NULL.
  Imported bills get NULL (Sam tags them afterwards).

- **Files.** `attachmentHashes[]` become `record_files` rows with role `attachment`;
  `statementEntries[]` (`{hash, addedAt, label}`) become role `statement` with `name = label` and
  `meta.added_utc` (§2.13).
- **Payments** are child rows in `bill_payments` (§2.3), not a list on the bill, so company
  history, budget actuals and agents can query them.
- **`origin = 'cypherlog'`** marks a bill that came from a CypherLog subscription. Its CypherLog
  address and any tags FiatLife doesn't map are kept in
  `extensions_json["org.cypherlog.subscription"] = {"kind", "d_tag", "preserved_tags"}`. FiatLife
  no longer writes kind 37004 events back (ground rule 3); CypherLog links the bill instead
  (CL §2.11, relation `bill`).
- **`next_due_date`** is the next unpaid due date by today's rule (§6.1), recomputed on every
  write to the bill or its payments and by the daily scan. It is never imported; it is derived.

### 2.3 Bill payments — `fiatlife:bill_payment:<id>`, `/bill-payments` (child of a bill)

```sql
CREATE TABLE bill_payments (
  -- RECORD COLUMNS
  bill_id     TEXT NOT NULL REFERENCES bills(id) ON DELETE CASCADE,
  paid_date   TEXT NOT NULL,          -- paymentHistory[].date (date)
  amount      TEXT NOT NULL,          -- paymentHistory[].amount (money)
  note        TEXT
);
CREATE INDEX idx_bill_payments_bill ON bill_payments (bill_id, paid_date DESC);
```

For a CypherLog subscription, payments come from its `fiatlife_payment` tags (`"<ms>|<amount>"`).

### 2.4 Credit cards and loans — `fiatlife:credit_account:<id>`, `/credit-accounts`

Today's `fiatlife/credit/<id>` (`CreditAccount`), one table for every type, revolving and
amortizing. Mortgage-only columns are NULL or default on other types, as today. Today's `type` is
`account_type` here and on bank accounts (§2.5): in every answer `type` is the record's ref type.

```sql
CREATE TABLE credit_accounts (
  -- RECORD COLUMNS
  name                         TEXT NOT NULL CHECK (length(trim(name)) BETWEEN 1 AND 200),
  account_type                 TEXT NOT NULL DEFAULT 'OTHER' CHECK (account_type IN   -- type
                                 ('CREDIT_CARD','MORTGAGE','CAR_LOAN','STUDENT_LOAN','PERSONAL_LOAN','HELOC','RETIREMENT_LOAN','OTHER')),
  institution                  TEXT,
  account_number_last4         TEXT CHECK (account_number_last4 IS NULL OR length(account_number_last4) <= 4),
  apr                          REAL NOT NULL DEFAULT 0,
  standard_apr                 REAL,
  promotional_apr              REAL,
  promotional_apr_end_date     TEXT,     -- promotionalAprEndDate (date)
  promotion_applies_to         TEXT CHECK (promotion_applies_to IS NULL OR promotion_applies_to IN ('PURCHASES','BALANCE_TRANSFER','BOTH')),
  deferred_interest            INTEGER NOT NULL DEFAULT 0 CHECK (deferred_interest IN (0, 1)),
  current_balance              TEXT NOT NULL DEFAULT '0',   -- money
  statement_balance_as_of_utc  TEXT,     -- statementBalanceAsOfMillis (instant)
  statement_amount_due         TEXT,     -- money
  due_day                      INTEGER NOT NULL DEFAULT 1 CHECK (due_day BETWEEN 1 AND 31),
  credit_limit                 TEXT NOT NULL DEFAULT '0',
  minimum_payment_type         TEXT NOT NULL DEFAULT 'PERCENT_OF_BALANCE'
                                 CHECK (minimum_payment_type IN ('FIXED','PERCENT_OF_BALANCE','FULL_BALANCE')),
  minimum_payment_value        REAL NOT NULL DEFAULT 2.0,   -- a percentage or, for FIXED, dollars (as today)
  original_principal           TEXT NOT NULL DEFAULT '0',
  term_months                  INTEGER CHECK (term_months IS NULL OR term_months > 0),
  monthly_payment_amount       TEXT,
  start_date                   TEXT,     -- startDate (date)
  end_date                     TEXT,     -- endDate (date)
  annual_fee_amount            TEXT NOT NULL DEFAULT '0',
  annual_fee_renewal_date      TEXT,     -- annualFeeRenewalDateMillis (date)
  annual_fee_frequency         TEXT NOT NULL DEFAULT 'ANNUALLY',   -- BillFrequency names
  home_price                   TEXT NOT NULL DEFAULT '0',
  annual_property_tax          TEXT NOT NULL DEFAULT '0',
  annual_home_insurance        TEXT NOT NULL DEFAULT '0',
  monthly_hoa                  TEXT NOT NULL DEFAULT '0',
  monthly_pmi                  TEXT NOT NULL DEFAULT '0',
  extra_monthly_principal      TEXT NOT NULL DEFAULT '0',
  property_tax_escrowed        INTEGER NOT NULL DEFAULT 1 CHECK (property_tax_escrowed IN (0, 1)),
  home_insurance_escrowed      INTEGER NOT NULL DEFAULT 1 CHECK (home_insurance_escrowed IN (0, 1)),
  hoa_escrowed                 INTEGER NOT NULL DEFAULT 0 CHECK (hoa_escrowed IN (0, 1)),
  pmi_escrowed                 INTEGER NOT NULL DEFAULT 1 CHECK (pmi_escrowed IN (0, 1)),
  payment_bill_id              TEXT REFERENCES bills(id),
  annual_fee_bill_id           TEXT REFERENCES bills(id),
  property_tax_bill_id         TEXT REFERENCES bills(id),
  home_insurance_bill_id       TEXT REFERENCES bills(id),
  hoa_bill_id                  TEXT REFERENCES bills(id),
  pmi_bill_id                  TEXT REFERENCES bills(id),
  notes                        TEXT,
  simplefin_account_key        TEXT,     -- 'conn_id:account_id'; balances then come from sync (§6.2)
  simplefin_balance            TEXT,     -- money, owed (positive)
  simplefin_balance_as_of_utc  TEXT      -- instant
);
```

Files: `attachmentHashes[]` → role `attachment`, `statementEntries[]` → role `statement`.

### 2.5 Bank accounts — `fiatlife:bank_account:<id>`, `/bank-accounts`

Today's `fiatlife/settings/bank/<id>` (`BankAccount`). They become ordinary records; they were
"settings" only because of where the d-tag happened to live.

```sql
CREATE TABLE bank_accounts (
  -- RECORD COLUMNS
  name                   TEXT NOT NULL CHECK (length(trim(name)) BETWEEN 1 AND 200),
  account_type           TEXT NOT NULL DEFAULT 'CHECKING' CHECK (account_type IN ('CHECKING','SAVINGS','RETIREMENT','INVESTMENT')),
                                                      -- missing on old records: CHECKING, as bankAccountType() does
  balance                TEXT,                        -- money
  available_balance      TEXT,                        -- money
  balance_as_of_utc      TEXT,                        -- balanceAsOf (instant)
  simplefin_account_key  TEXT
);
CREATE UNIQUE INDEX idx_bank_accounts_simplefin ON bank_accounts (household_id, owner_user_id, simplefin_account_key)
  WHERE simplefin_account_key IS NOT NULL AND deleted_utc IS NULL;
```

### 2.6 Bitcoin wallets — `fiatlife:btc_wallet:<id>`, `/btc-wallets`

Today's `fiatlife/btc/<id>`. The amount is typed by hand, or follows a NoMoXcel wallet (§2.20).

```sql
CREATE TABLE btc_wallets (
  -- RECORD COLUMNS
  name        TEXT NOT NULL CHECK (length(trim(name)) BETWEEN 1 AND 200),
  sats        INTEGER NOT NULL DEFAULT 0 CHECK (sats >= 0),
  retirement  INTEGER NOT NULL DEFAULT 0 CHECK (retirement IN (0, 1)),
  notes       TEXT
);
```

### 2.7 Physical cash — `fiatlife:cash_holding:<id>`, `/cash-holdings`

Today's `fiatlife/cash/<id>` (`PhysicalCash`).

```sql
CREATE TABLE cash_holdings (
  -- RECORD COLUMNS
  name    TEXT NOT NULL CHECK (length(trim(name)) BETWEEN 1 AND 200),
  amount  TEXT NOT NULL DEFAULT '0',    -- money
  notes   TEXT
);
```

### 2.8 Goals — `fiatlife:goal:<id>`, `/goals`

Today's `fiatlife/goal/<id>` (`FinancialGoal`).

```sql
CREATE TABLE goals (
  -- RECORD COLUMNS
  name                  TEXT NOT NULL CHECK (length(trim(name)) BETWEEN 1 AND 200),
  category              TEXT NOT NULL DEFAULT 'GENERAL_SAVINGS' CHECK (category IN
                          ('EMERGENCY_FUND','RETIREMENT','HOUSE_DOWN_PAYMENT','CAR_PURCHASE','VACATION','WEDDING',
                           'EDUCATION','DEBT_PAYOFF','GENERAL_SAVINGS','INVESTMENT','HOME_IMPROVEMENT','MEDICAL','OTHER')),
  target_amount         TEXT NOT NULL DEFAULT '0',
  current_amount        TEXT NOT NULL DEFAULT '0',
  monthly_contribution  TEXT NOT NULL DEFAULT '0',
  target_date           TEXT,           -- targetDate (date)
  notes                 TEXT,
  color                 TEXT NOT NULL DEFAULT '#4CAF50' CHECK (color GLOB '#[0-9A-Fa-f][0-9A-Fa-f][0-9A-Fa-f][0-9A-Fa-f][0-9A-Fa-f][0-9A-Fa-f]')
);
```

### 2.9 Monthly budget — `fiatlife:monthly_budget:<id>`, `/monthly-budgets` (one per household, §1.5)

Today's `fiatlife/budget` (`BudgetConfig`). The ref type is `monthly_budget`, not `budget`, a name
once kept for home-project budgets. Those stay in CypherLog (PROPOSALS F9).

```sql
CREATE TABLE monthly_budgets (
  -- RECORD COLUMNS
  period_month         TEXT NOT NULL CHECK (period_month GLOB '[0-9][0-9][0-9][0-9]-[0-1][0-9]'),
  categories_json      TEXT NOT NULL DEFAULT '[]'   -- [{key, kind, target, manual_spent}]
);
```

Each category is `{key, kind, target, manual_spent}`: `key` is a `BillGeneralCategory` name or a
variable key (`GROCERIES`, `DINING`, …) or `PERSONAL_SPENDING:<user id>`, one member's own spending
money (variable; everyone sees its amounts), `target` and `manual_spent` are money strings, and `kind`
(`bill` or `variable`) is derived from the key on every write, as `normalizeBudgetConfig()` does
today. Today the web app writes `kind` in lower case and Android in upper case (PROPOSALS, finding
3); the server accepts either and stores lower case. Unknown or repeated keys are refused with
`400 validation error: categories`, and so is a personal line for someone who isn't a member. The line
of someone who has left goes at the next edit.

Two people edit this one record, so the web app sends only what its own screen changed, on top of the
latest version, and tries again after a `409`: a target is the last one set, and spending both people
added to one line adds up. The first to open a new month starts it at zero, once.

### 2.10 Paycheck settings — `fiatlife:paycheck_settings:<id>`, `/paycheck-settings` (one per person, §1.5)

The settings part of today's single `fiatlife/salary` record (`SalaryConfig`): everything except
`payRateHistory` and `paycheckLog`, which become rows of their own (§2.11, §2.12).

```sql
CREATE TABLE paycheck_settings (
  -- RECORD COLUMNS
  name                       TEXT NOT NULL DEFAULT 'My Salary',
  pay_type                   TEXT NOT NULL DEFAULT 'HOURLY' CHECK (pay_type IN ('HOURLY','SALARY')),
  hourly_rate                TEXT NOT NULL DEFAULT '0',     -- money
  annual_salary              TEXT NOT NULL DEFAULT '0',     -- money
  standard_hours_per_period  REAL NOT NULL DEFAULT 80,
  overtime_hours             REAL NOT NULL DEFAULT 0,
  overtime_multiplier        REAL NOT NULL DEFAULT 1.5,
  pay_frequency              TEXT NOT NULL DEFAULT 'BIWEEKLY' CHECK (pay_frequency IN ('WEEKLY','BIWEEKLY','SEMIMONTHLY','MONTHLY')),
  filing_status              TEXT NOT NULL DEFAULT 'SINGLE' CHECK (filing_status IN
                               ('SINGLE','MARRIED_FILING_JOINTLY','MARRIED_FILING_SEPARATELY','HEAD_OF_HOUSEHOLD')),
  state                      TEXT,
  county                     TEXT,
  allowances                 INTEGER NOT NULL DEFAULT 0 CHECK (allowances >= 0),
  pre_tax_deductions_json    TEXT NOT NULL DEFAULT '[]',    -- [Deduction], as sent
  post_tax_deductions_json   TEXT NOT NULL DEFAULT '[]',
  direct_deposits_json       TEXT NOT NULL DEFAULT '[]',    -- [DirectDeposit]
  tax_overrides_json         TEXT NOT NULL DEFAULT '{}',    -- TaxOverrides
  first_payday_of_year       TEXT,                          -- firstPaydayOfYearMillis (date)
  closed_years_json          TEXT NOT NULL DEFAULT '[]'     -- [{year}], §2.23
);
```

Deductions, direct deposits and tax overrides stay structured lists inside the settings row: the
paycheck calculator edits them as a set, nothing else points at them, and they hold no files.

### 2.11 Pay changes — `fiatlife:pay_change:<id>`, `/pay-changes` (child of paycheck settings)

Today's `SalaryConfig.payRateHistory[]` (`PayRateChange`): raises and pay-type changes with the
date they took effect.

```sql
CREATE TABLE pay_changes (
  -- RECORD COLUMNS
  paycheck_settings_id       TEXT NOT NULL REFERENCES paycheck_settings(id) ON DELETE CASCADE,
  effective_date             TEXT NOT NULL,        -- effectiveDate (date)
  pay_type                   TEXT CHECK (pay_type IS NULL OR pay_type IN ('HOURLY','SALARY')),
  hourly_rate                TEXT,                 -- money
  annual_salary              TEXT,                 -- money
  standard_hours_per_period  REAL,
  note                       TEXT
);
CREATE INDEX idx_pay_changes_settings ON pay_changes (paycheck_settings_id, effective_date);
```

### 2.12 Paychecks — `fiatlife:paycheck:<id>`, `/paychecks` (child of paycheck settings)

Today's `SalaryConfig.paycheckLog[]` (`PaycheckLogEntry`): paychecks the person logged from a
paystub.

```sql
CREATE TABLE paychecks (
  -- RECORD COLUMNS
  paycheck_settings_id         TEXT NOT NULL REFERENCES paycheck_settings(id) ON DELETE CASCADE,
  pay_date                     TEXT NOT NULL,       -- payDate (date)
  gross_pay                    TEXT NOT NULL,       -- money
  net_pay                      TEXT NOT NULL,       -- money
  total_taxes                  TEXT,                -- money
  total_pre_tax_deductions     TEXT,
  total_post_tax_deductions    TEXT,
  overtime_hours               REAL,
  notes                        TEXT,
  earnings_json                TEXT NOT NULL DEFAULT '[]',   -- [PaycheckLineItem {id, label, amount, hours}], as sent
  taxes_json                   TEXT NOT NULL DEFAULT '[]',
  pre_tax_deductions_json      TEXT NOT NULL DEFAULT '[]',
  post_tax_deductions_json     TEXT NOT NULL DEFAULT '[]',
  employer_contributions_json  TEXT NOT NULL DEFAULT '[]',
  deposits_json                TEXT NOT NULL DEFAULT '[]',   -- [{id, accountName, goesTo, accountId, amount}]
  auto_generated               INTEGER NOT NULL DEFAULT 0 CHECK (auto_generated IN (0, 1)),
  bonus                        INTEGER NOT NULL DEFAULT 0 CHECK (bonus IN (0, 1))
);
CREATE INDEX idx_paychecks_settings ON paychecks (paycheck_settings_id, pay_date DESC);
```

The paystub (`attachmentHash`, `attachmentLabel`) is a `record_files` row with role `paystub`.
Line-item amounts inside the `*_json` lists are kept as the JSON numbers they were sent as: they
are a copy of a paystub, not something the server sums (ground rule 6).

**A bonus check** (`bonus`) is a bonus paid apart from the regular paychecks, such as a yearly one (Sam,
30 Dec 2026). It is taxed wages, so it counts in the year's totals, the tax estimate and the W-2 match. It is
left out of everything read from regular pay: raises and the starting rate, which paydays are missing, the
withholding and overtime expected of the paychecks to come. A paycheck whose every earnings line is a bonus
is one without the mark, so those logged before it existed count too, closed years included. The rule is in
three places: web `isBonusCheck`, Android `isBonusCheck`, server `paystubs::is_bonus`.

**Where it was deposited** (`deposits`, Sam, 30 Dec 2026) is each part of the net pay and where it went. It
starts from the usual split in the settings (`direct_deposits`, §2.10) and is kept with the paycheck, so a
later change of the split leaves past ones alone. An empty list means nobody recorded it, never that it all
went to checking.
- `goesTo` is `CHECKING`, `SAVINGS`, `INVESTMENT`, `BITCOIN` or `OTHER`, in both lists. A split from before it
  existed is read from its account's type or its name: `placeOf` in web `lib/deposits.ts` and Android
  `Deposits.kt`.
- `accountId` is the bank account or bitcoin wallet, when it is one here. It isn't checked or followed by the
  server: the name and `goesTo` beside it still say where the money went once the account is gone.
- **It never changes a balance.** The bank sync, NoMoXcel and the person say what an account holds; this only
  says how much of the pay was sent there. Savings, investments and bitcoin count as saved in the budget.

### 2.13 Files

As CypherLog (CL §2.16, its P3, accepted): one `record_files` table for every record type, instead
of B §11's `<record>_files` per type. FiatLife's version:

```sql
CREATE TABLE record_files (
  id            TEXT PRIMARY KEY,
  household_id  TEXT NOT NULL REFERENCES households(id) ON DELETE CASCADE,
  record_type   TEXT NOT NULL,          -- 'bill', 'bill_statement', 'credit_account', 'paycheck'
  record_id     TEXT NOT NULL,
  role          TEXT NOT NULL CHECK (role IN ('attachment', 'statement', 'paystub')),
  sha256        TEXT NOT NULL CHECK (length(sha256) = 64),
  status        TEXT NOT NULL DEFAULT 'stored' CHECK (status IN ('stored', 'missing')),
  name          TEXT,                   -- statement label, paystub label
  mime          TEXT,                   -- detected from the bytes (B §11); NULL while missing
  bytes         INTEGER,
  meta_json     TEXT NOT NULL DEFAULT '{}',   -- statement {added_utc}
  position      INTEGER NOT NULL DEFAULT 0,
  created_utc   TEXT NOT NULL,
  created_by    TEXT NOT NULL
);
CREATE INDEX idx_record_files_record ON record_files (record_id);
CREATE UNIQUE INDEX idx_record_files_once ON record_files (record_id, role, sha256);
```

- `status = 'missing'` is new compared with CypherLog: a record that referenced a Blossom blob
  the export couldn't fetch (EF `blobs.missing`) keeps the reference, so nothing is lost and a
  later upload of the same bytes fills it in (`stored`, same hash). `stored` rows have a `files`
  row (crate) with those bytes.
- A file row is part of its record: read, written and hidden with it; changing a record's files
  is a write to the record (`version` + 1).
- Files are served only through their record (`GET …/<plural>/{id}/files/{file id}`), with the
  record's access check and B §11's headers.

### 2.14 Links

The crate's `record_links` (B §6, TS §12.4), unchanged. Relations FiatLife uses:

| Relation | From | To | Notes |
|---|---|---|---|
| `related` | anything | any ref | Default |

Payments linked to CypherLog's businesses and projects aren't rows here: a transaction isn't a record (§2.19).
Nor is the NoMoXcel wallet a bitcoin wallet follows, which decides a figure (§2.20).

CypherLog's appliance-to-bill links (`bill`) live in CypherLog and point here; FiatLife sees them
as backlinks (`POST /backlinks`) and in `GET /links?ref=…` under `linked_from` when the person has
granted CypherLog a `peer_app` token.

### 2.15 Preferences

The crate's per-person `user_preferences` (`GET/PUT /households/{slug}/preferences`) holds what
`fiatlife/settings/app` holds today and still matters: `flags` (the app's feature-flag map),
`schemaVersion`, and device-independent display choices. The web app's Getting started card keeps its ticks in
`flags.gettingStarted`; no such flag means it was never shown. `blossomUrl` is relay-era and isn't kept
as a preference (the importer reads it only to report it, §8.6). Android's per-device settings
(PIN, reminder days, theme) stay on the device.

### 2.16 SimpleFIN

SimpleFIN is a connection, not a record: it has no card, no ref and no feed entry, and only its
person ever sees it. Its secret is a crate `credentials` row; its state is two app tables.

```sql
-- One connection per person per household. No secret here.
CREATE TABLE simplefin_connections (
  household_id        TEXT NOT NULL REFERENCES households(id) ON DELETE CASCADE,
  user_id             TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  credential_id       TEXT NOT NULL REFERENCES credentials(id) ON DELETE CASCADE,
  connected_utc       TEXT NOT NULL,
  last_fetched_utc    TEXT,
  last_result         TEXT CHECK (last_result IS NULL OR last_result IN ('ok', 'failed', 'needs_reentry')),
  fetches_today       INTEGER NOT NULL DEFAULT 0,
  fetch_day           TEXT,                 -- home-zone date fetches_today counts
  imported_from       TEXT,                 -- 'nostr:<event id>' when it came from the export
  last_attempt_utc    TEXT,                 -- when SimpleFIN was last asked, whatever came of it
  failures            INTEGER NOT NULL DEFAULT 0,  -- in a row
  PRIMARY KEY (household_id, user_id)
);

-- The accounts SimpleFIN last returned, so the app can offer "link this account" without a fetch.
CREATE TABLE simplefin_accounts (
  household_id        TEXT NOT NULL REFERENCES households(id) ON DELETE CASCADE,
  user_id             TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  account_key         TEXT NOT NULL,        -- 'conn_id:account_id'
  name                TEXT,
  institution         TEXT,
  balance             TEXT,                 -- money as SimpleFIN reports it (negative for debt)
  available_balance   TEXT,
  balance_date_utc    TEXT,
  seen_utc            TEXT NOT NULL,
  PRIMARY KEY (household_id, user_id, account_key)
);
```

- **The access URL** is a `credentials` row with `owner_user_id` = the person,
  `household_id` = the household and `kind = 'simplefin_access_url'`, sealed under B §9 (the
  associated data binds row ID, owner, household and kind, so a copied blob won't open). It is
  never returned by any route, report, log, job payload, export, backup export or MCP result.
  Connecting claims the URL on the server from the setup token the person pastes (as today's
  `/simplefin/connect` does), so the URL never passes through a browser.
- A row that won't decrypt shows `last_result = 'needs_reentry'`; the person connects again.
- B §9 puts these routes under `/admin/credentials`; SimpleFIN is one person's bank access, not a
  server-wide secret, so FiatLife needs per-person credential helpers in the crate
  (PROPOSALS F3).

### 2.17 Balances by day

What each account held at the end of each day, so the app can draw net worth over time. The server
writes these rows itself; they aren't records and never appear in the feed. Nothing before the first
day can be filled in.

```sql
CREATE TABLE balance_days (
  household_id     TEXT NOT NULL REFERENCES households(id) ON DELETE CASCADE,
  record_type      TEXT NOT NULL,            -- bank_account, cash_holding, btc_wallet, credit_account
  record_id        TEXT NOT NULL,
  day              TEXT NOT NULL,            -- home-zone date
  value            TEXT NOT NULL,            -- balance, amount, sats or current_balance
  home_price       TEXT,                     -- mortgages
  PRIMARY KEY (record_id, day)
);
CREATE TABLE btc_price_days (
  day              TEXT PRIMARY KEY,
  usd              TEXT NOT NULL             -- the last price fetched that day
);
```

- Any write to an account (a person's, SimpleFIN's, the importer's) updates its row for today, and
  `balance_day` (§6) adds a row for every account once a day. The last write of a day is what it keeps.
- A day without a row (the server was off) reads as the day before it.
- Who may see a past balance is whoever may see the account **now**. So an account shared today shows
  its past to the household, and one made private takes its past with it.
- A deleted account leaves every past day too, as it leaves every other sum (B2); restoring it brings
  them back, and a hard delete removes the rows.

### 2.18 Bank transactions

What SimpleFIN says went in and out of each linked account, and the category of each. As with §2.17 the
server writes these rows; they aren't records, and never appear in the feed, search or cards.

```sql
CREATE TABLE bank_transactions (
  id               TEXT PRIMARY KEY,
  household_id     TEXT NOT NULL REFERENCES households(id) ON DELETE CASCADE,
  account_type     TEXT NOT NULL,            -- bank_account or credit_account
  account_id       TEXT NOT NULL,
  external_id      TEXT NOT NULL,            -- the bank's id, unique within the account
  date             TEXT NOT NULL,            -- home-zone day it posted (or was made, while pending)
  pending          INTEGER NOT NULL,
  amount           TEXT NOT NULL,            -- negative: money out
  description      TEXT NOT NULL,
  payee            TEXT NOT NULL,
  memo             TEXT NOT NULL,
  merchant         TEXT NOT NULL,            -- payee or description without store numbers, dates, …
  category         TEXT,
  splits_json      TEXT,                     -- [{category, amount}] when category is SPLIT
  source           TEXT,                     -- person, rule, agent or match
  set_by           TEXT,                     -- user:<id> or agent:<token id>
  set_utc          TEXT,
  rule_id          TEXT,
  batch_id         TEXT,                     -- the agent's run, to undo it
  bill_id          TEXT,
  payment_id       TEXT,                     -- the bill_payment this money is
  not_a_bill       INTEGER NOT NULL DEFAULT 0,
  bill_auto        INTEGER NOT NULL DEFAULT 0, -- the server tied it by itself
  payment_made     INTEGER NOT NULL DEFAULT 0, -- the payment was recorded because of it
  paid_before      TEXT,                     -- the bill's last_paid_date before that
  price_kept       INTEGER NOT NULL DEFAULT 0, -- a person said this amount isn't the new price
  created_utc      TEXT NOT NULL,
  UNIQUE (account_id, external_id)
);
-- How far each account has been read, and under which SimpleFIN key.
CREATE TABLE transaction_accounts (account_id TEXT PRIMARY KEY, household_id TEXT NOT NULL, account_key TEXT NOT NULL, through_utc TEXT NOT NULL);
-- Every merchant that is, or begins with, these words gets this category.
CREATE TABLE merchant_rules (id TEXT PRIMARY KEY, household_id TEXT NOT NULL, owner_user_id TEXT NOT NULL, merchant TEXT NOT NULL, category TEXT NOT NULL, made_by TEXT NOT NULL, created_utc TEXT NOT NULL, UNIQUE (household_id, owner_user_id, merchant));
-- One agent's work, until it has been quiet for an hour.
CREATE TABLE category_batches (id TEXT PRIMARY KEY, household_id TEXT NOT NULL, user_id TEXT NOT NULL, made_by TEXT NOT NULL, created_utc TEXT NOT NULL, last_utc TEXT NOT NULL);
-- Charges from this merchant pay this bill: what a person's yes taught.
CREATE TABLE bill_merchants (bill_id TEXT NOT NULL, merchant TEXT NOT NULL, household_id TEXT NOT NULL, owner_user_id TEXT NOT NULL, auto INTEGER NOT NULL, since TEXT NOT NULL, PRIMARY KEY (bill_id, merchant, owner_user_id));
```

- **Who sees one:** whoever can see its account now, as in §2.17. A hard-deleted account takes its
  transactions with it. If two members each link the same bank account, each has a copy.
- **Categories** are the budget's keys (§2.9), so spending lands on its budget line, plus three that
  aren't spending: `INCOME`, `TRANSFER` and `HIDDEN`. `SPLIT` means the parts are in `splits_json`.
- **Where a category comes from**, first match wins: a person's choice; a merchant rule (the account
  owner's, then, on a shared account, another member's; the longest match); an agent (F15); then what the
  server can tell: money moving in a loan or investment account, both sides of a transfer (the same amount
  within four days, and either bank calls it a transfer or payment), a card's payment received, a payment
  already recorded on a bill, and pay (a logged paycheck's net, or one of its deposits, within four days). Rules and matches are worked out again after each sync and change.
- **Bills.** A charge belongs to the due date nearest to it, which may be one that `next_due_date` has
  already moved past. A date with a statement (§2.22) expects that statement's amount, any other the bill's.
  A charge of exactly an unpaid statement's amount can pay it early, from the due date before on. If that
  date has no payment, a bill the charge looks like (a telling word of its
  company or name, within a tenth of the amount, within ten days) is offered as `suggested_bill`, with any
  `others` it could be, until a person has sorted it. A person's yes records the payment, and teaches that
  this merchant pays this bill (Sam, 29 Dec 2026); on another member's accounts, only shared ones.
- **Marked paid by the server.** After each sync and each yes, a charge from a merchant that was taught
  marks its bill paid (`bill_auto`) when it is no longer pending, is later than the charge it was learned
  from, is within a tenth of the expected amount, fits no other bill, and no other charge fits that due date.
  Otherwise it is offered as above, at any amount. Card and loan payments are always asked about. Merchants
  that stand for many payees (checks, Zelle…) teach nothing.
- **Taking it back.** A payment recorded because of a charge is removed, the bill is due again, and that
  merchant's charges are only offered until the next yes. A payment recorded by hand stays. One removed
  from the bill itself isn't recorded again.
- **Prices.** When the newest payment of a bill that costs the same each time (not utilities, fuel,
  groceries, medical or cards, nor any bill with statements) differs from its amount, `old_price` holds the amount until a person updates
  the bill or keeps its price.

### 2.19 Payments linked to CypherLog

Which business or project a payment was for (Sam, 22 Dec 2026). FiatLife owns the money and every link;
CypherLog owns the businesses and projects, a project's budget included, and shows its payments without
storing them (CL §4.1).

```sql
CREATE TABLE transaction_links (
  transaction_id   TEXT NOT NULL REFERENCES bank_transactions(id) ON DELETE CASCADE,
  role             TEXT NOT NULL,            -- business or project
  ref              TEXT NOT NULL,            -- cypherlog:company:<id>, cypherlog:project:<id>, or empty: a person's "none"
  source           TEXT NOT NULL,            -- person or rule
  set_by           TEXT NOT NULL,
  set_utc          TEXT,
  rule_id          TEXT,
  PRIMARY KEY (transaction_id, role)
);
-- Every payment to a merchant that is, or begins with, these words belongs to this business.
CREATE TABLE link_rules (id TEXT PRIMARY KEY, household_id TEXT NOT NULL, owner_user_id TEXT NOT NULL, merchant TEXT NOT NULL, ref TEXT NOT NULL, shared INTEGER NOT NULL, created_utc TEXT NOT NULL, UNIQUE (household_id, owner_user_id, merchant));
```

- **One business and one project** each, at most. Transfers and income can't be linked; a payment left out
  of spending (`HIDDEN`) can, and counts.
- **Rules** link businesses only, and are worked out again after each sync and change, as §2.18's are. A
  person's choice wins, "none" included. `shared` says whether CypherLog showed the business to the whole
  household when the rule was saved; only then does the rule reach shared accounts.
- **Names come from CypherLog** when a transaction is read, with the reader's own key, and are never stored.
  A payment on a shared account takes only a business or project shared in CypherLog. If one is made private
  later, only the person who set the link still sees that there is one, with `name: null` where CypherLog
  doesn't answer or no longer shows it.
- **What was paid** is money out less refunds, pending included. It counts only transactions the key's
  person can see now, and so do the count and the first date.
- **Keys.** Each person makes one in each app and pastes it into the other (crate `peer_app` tokens, scope
  `peer`). That scope reaches `GET /linked-payments` here and CypherLog's list of names there, and nothing else.

### 2.20 Bitcoin wallets that follow NoMoXcel

NoMoXcel knows each coin, so a wallet's total needn't be typed here too (Sam, 24 Dec 2026).

```sql
CREATE TABLE wallet_links (
  wallet_id        TEXT PRIMARY KEY REFERENCES btc_wallets(id) ON DELETE CASCADE,
  ref              TEXT NOT NULL,            -- nomoxcel:wallet:<id>
  shared           INTEGER NOT NULL CHECK (shared IN (0, 1)),
  held_sats        INTEGER NOT NULL CHECK (held_sats >= 0),
  shared_sats      INTEGER NOT NULL CHECK (shared_sats >= 0),
  as_of_utc        TEXT NOT NULL
);
CREATE INDEX wallet_links_ref ON wallet_links(ref);
```

- **The total is written into `btc_wallets.sats`**, so net worth, its history, cards and a phone's offline
  copy all use it and nothing is added twice. While a wallet is linked, other `sats` are refused (`400`).
- **Only the wallet's owner links it**, and the server asks NoMoXcel (`GET /wallet-totals`) with that
  person's own key. One wallet here follows a NoMoXcel wallet at a time, among those a person can see.
- **Who sees what.** A shared wallet follows only one shared in NoMoXcel, and shows `shared_sats`: the coins
  the whole household sees there. A private one shows `held_sats`. Sharing a wallet changes its figure in the
  same write, and drops its past days when they counted coins the household can't see.
- **When.** The job `nomoxcel_sync` asks every ten minutes. If NoMoXcel is stopped, turns the key down, or no
  longer shows the wallet, the last total stays with the time it was read. It is never read as zero.
- **On the record**: `nomoxcel_ref` and `nomoxcel_as_of_utc`, null when typed by hand. The feed carries a new
  time once an hour, and a new total at once.
- Unlinking keeps the last total, to edit by hand. Deleting a wallet unlinks it.
- **The key** is a `peer_app` token made in NoMoXcel's Settings. It opens that one route there, which has no
  address, transaction or cost. NoMoXcel needs no key from here.

### 2.21 Paychecks an agent reads from a paystub

An agent with the person's paystub fills in the paycheck, and the person logs it (Sam, 28 Dec 2026).

```sql
CREATE TABLE draft_paystubs (
  draft_id         TEXT PRIMARY KEY REFERENCES drafts(id) ON DELETE CASCADE,
  sha256           TEXT NOT NULL CHECK (length(sha256) = 64),
  name             TEXT NOT NULL
);
CREATE INDEX draft_paystubs_sha ON draft_paystubs(sha256);
```

- **It is a crate draft** of type `paycheck`, for the key's own person. Nothing is logged until that person
  approves it (`/drafts/{id}/done`), which the web app does from "Paychecks to review" after saving their
  changes to the draft.
- **The lines must add up.** Earnings come to `gross_pay`, and `gross_pay` less taxes and deductions to
  `net_pay`, to the cent; otherwise `400`, naming the field and what the sender's own lines came to. The
  totals are worked out here, not sent. Employer contributions count toward neither.
- **Deposits** (`deposits`) are optional, and must come to `net_pay`. The review form matches their names to the
  person's usual split, and uses that split when there are none.
- **The same payday twice** isn't refused, since a bonus can be paid on a payday. The answer lists what is
  already logged or waiting for that day, and the review form warns. Logging takes the place of an estimate.
  A bonus check (`bonus`, §2.12) and a paycheck on one day are apart: neither warns of or replaces the other.
- **The paystub** is, with a bill's statement (§2.22), the only file an agent's key can send: a PDF or picture up to 10 MB, onto a draft that key
  made, and nowhere else. It is kept as long as the draft is, then moves to the paycheck (§2.13) or goes.
- Pay period dates and year-to-date figures have no fields; the dates can go in `notes`.

### 2.22 Bill statements — `fiatlife:bill_statement:<id>`, `/bill-statements` (child of a bill)

What a bill whose amount and date change, such as a utility's, came to each time. An agent reads one from
the statement and the person adds it (Sam, 29 Dec 2026). Usage (kWh, gallons) isn't kept here: that is
CypherLog's.

```sql
CREATE TABLE bill_statements (
  -- RECORD COLUMNS
  bill_id       TEXT NOT NULL REFERENCES bills(id) ON DELETE CASCADE,
  due_date      TEXT NOT NULL,
  amount        TEXT NOT NULL,          -- above zero
  period_start  TEXT,
  period_end    TEXT,
  note          TEXT
);
CREATE UNIQUE INDEX idx_bill_statements_due ON bill_statements (bill_id, due_date) WHERE deleted_utc IS NULL;
```

- **One for each due date**, and none for a card's or loan's bill or a cancelled one. Always shared, as bills
  are. Its file is a `record_files` row with role `statement`.
- **The bill follows its newest.** Adding it, or correcting its date or amount, sets the bill's `amount`,
  `due_day` and `renewal_date` (the exact due date) and makes it unpaid, in the same write. Every due-date
  rule (§6.1) already follows `renewal_date`, so a phone needs nothing new. It is left paid if a payment of
  exactly that amount was already made for that date. One for a date the bill has moved past is history only.
- **Paid early.** A payment made after the due date before covers the statement: `last_paid_date` becomes the
  statement's due date, and the bill moves on. The payment itself keeps its own day. A charge that pays an
  older date than the newest statement's only adds its payment.
- **Removing one** leaves the bill's amount and date as they are.
- **From an agent** it is a crate draft of type `bill_statement`, as in §2.21: the key can't add it, only send
  its file, which is kept in `draft_paystubs` while the draft waits. Without a `bill_id` the draft holds
  `biller` and `kind`, and the person picks the bill or adds one from "Statements to review". The answer lists
  what is already added or waiting for that date.

### 2.23 Closing a year, W-2s and tax returns

A person closes a year once its paychecks are in, and may keep that year's W-2s and finished tax return beside
it (Sam, 30 Dec 2026). A paycheck belongs to the year of its pay date, as on a W-2.

`paycheck_settings.closed_years_json` (`closed_years`: `[{"year": 2026}]`, each year once) holds the closed
ones. A paycheck dated in one can't be created, edited, moved in or out, restored or soft-deleted by itself:
`400`, naming the year. Taking the year off the list reopens it. A hard delete, which no client offers, and
deleting the whole paycheck record are not stopped.

```sql
CREATE TABLE tax_years (
  id, household_id, user_id,
  year          INTEGER NOT NULL,
  shared        INTEGER NOT NULL,     -- seen by the household; its person alone otherwise
  w2s_json      TEXT NOT NULL,        -- [{employer, wages, federal_withheld, social_security, medicare, state_withheld}]
  return_json   TEXT,                 -- {filing_status, agi, taxable_income, total_tax, federal_withheld, refund}
  version       INTEGER NOT NULL,
  updated_utc   TEXT NOT NULL,
  UNIQUE (household_id, user_id, year)
);
CREATE TABLE tax_files (id, tax_year_id, role, sha256, name, position);   -- role: w2, tax_return, state_return
```

- **Not a record type**, so that no agent's key, search, card, link, draft or change feed can reach one. Its
  routes are for a signed-in person only, and it is read when the Paycheck page opens.
- **Private** until its person shares it. Only they can change it. A year is saved whole, with
  `expected_version` (`0` for a new one); `409` when someone's copy is stale.
- **A joint return** is kept once, by whoever adds it, and shared.
- `refund` is below zero when tax was owed. The figures are copied from the paper and compared by the
  apps; the server works nothing out from them.

### 2.24 Tax figures by year

Brackets, standard deductions, the Social Security wage limit and state rates change every year. They are kept
here so that a new year needs no new version of the apps, and an agent can look them up (Sam, 30 Dec 2026).

```sql
CREATE TABLE tax_figures (
  household_id, year,                   -- PRIMARY KEY
  figures_json        TEXT NOT NULL,
  sources_json        TEXT NOT NULL,    -- [{title, url}], https only
  version             INTEGER NOT NULL,
  updated_by_user_id, updated_utc
);
CREATE TABLE tax_figure_drafts (id, household_id, year, user_id, token_id, figures_json, sources_json, message, updated_utc);
```

`figures` holds any of these, each whole:

| Part | Holds |
|---|---|
| `brackets` | `{rates: [percent, …], up_to: {<filing status>: [amount, …]}}`: rates rising, and for each of the four filing statuses where every bracket but the last ends |
| `standard_deduction` | `{<filing status>: amount}`, all four |
| `social_security_wage_base` | amount |
| `state_rates` | `{"PA": 3.07}`: percent, by two-letter code |

- **The household's**, not a person's, and not a record type: published figures, the same for everyone.
- **The apps carry their own** for the years they were made with (federal 2025 to 2027, state rates of 2026).
  What is saved here comes before those, part by part. A part a year has nowhere is taken from the last year
  before it, and the Paycheck page says so. The server works nothing out from them.
- **From an agent** they wait in `tax_figure_drafts` until a person uses them. Sending a year again replaces what
  the same key has waiting, under a new id, so a person can't use figures they didn't see (`409`). The web app
  shows them beside the year before and points out what moved more than usual.
- **What can't be right is refused** with `400`: amounts that don't rise, a filing status missing, joint below
  single, no source.
- A new kind of rule, such as the overtime deduction, still needs a new version of the apps.

## 3. Routes

Everything is under `/api/v1` and listed with its credential in `docs/openapi.json`, with the
crate's drift test (B §6). The routes every app has (auth, households, invitations, members,
tokens, drafts, changes, search, records by ref, cards, links, backlinks, peer cards,
notification channels, admin credentials, preferences, `/mcp`) come from the crate unchanged.

### 3.1 Record routes

For every type in §2, `/api/v1/households/{slug}/<plural>` with B §6's five operations and the
crate's restore:

| Type | Plural | List filters (all optional) | Order |
|---|---|---|---|
| company | `companies` | `include_archived` | name |
| bill | `bills` | `company_id`, `subcategory`, `credit_account_id`, `is_cancelled`, `origin` | `next_due_date` (none first) |
| bill_payment | `bill-payments` | `bill_id` | `paid_date` descending |
| bill_statement | `bill-statements` | `bill_id` | `due_date` descending |
| credit_account | `credit-accounts` | `account_type` | name |
| bank_account | `bank-accounts` | `account_type` | name |
| btc_wallet | `btc-wallets` | `retirement` | name |
| cash_holding | `cash-holdings` | — | name |
| goal | `goals` | `category` | `target_date` (none first) |
| monthly_budget | `monthly-budgets` | — | — (at most one per household) |
| paycheck_settings | `paycheck-settings` | — | — (at most one per person) |
| pay_change | `pay-changes` | `paycheck_settings_id` | `effective_date` |
| paycheck | `paychecks` | `paycheck_settings_id`, `year` | `pay_date` descending |

- A record in an answer is its columns (without `household_id`, `change_seq` and
  `extensions_json`, which appears as `extensions`), plus `ref`, `files` and `links`, exactly as
  CL §3.1. Money is a JSON string (`"1234.56"`).
- Create, edit (`expected_version`, `409` on a clash), soft and hard delete as B §6 and CL §3.1.
  Derived fields (`normalized_name`, `next_due_date`, a budget category's `kind`) can't be sent.
- A filter naming a record the caller can't see returns an empty list, never an error.
- Every list also takes `owner=me|<user id>|all` (§1.6), built with the crate's `list_filter` hook.

### 3.2 FiatLife's own routes

| Route | Needs | Does |
|---|---|---|
| `POST /households/{slug}/bills/{id}/pay` | `write`, may edit the bill | `{paid_date, amount, expected_version}`: adds a `bill_payments` row and sets the bill's `is_paid`, `last_paid_date` and `next_due_date` in one write (today `useBillPayment` updates the bill's JSON on the client) |
| `GET /households/{slug}/bills/due?within_days=30` | `read` | Live, uncancelled bills the caller can see with `next_due_date` ≤ today + `within_days` (0–366), overdue first: `{"due": [{ref, id, person, coverage, name, amount, carried_amount, next_due_date, days_until, auto_pay}], "debt": [{ref, id, person, name, amount, next_due_date, days_until}], "total": {count, amount, carried_amount}, "by_person": {"<user id>": {…as total}, "joint": {…}}}`. Takes `owner=` (§1.6). `debt` is credit accounts' minimum payments by their `due_day`, leaving out an account that a live bill already stands for (`credit_account_id`), so nothing counts twice; `total` and `by_person` count both lists |
| `GET /households/{slug}/net-worth` | `read` | From records the caller can see only: `{cash, physical_cash, invested, bitcoin_sats, bitcoin_usd, btc_price: {usd, as_of_utc, source} \| null, home_value, mortgage_debt, other_debt, assets, debt, total, by_person: {"<user id>": {…same fields}, "joint": {…}}}`; takes `owner=` (§1.6), money as strings, the same sums as `netWorth.ts` and Android's net-worth code today (shared vectors, F5) |
| `GET /households/{slug}/net-worth/history?days=90` | `read` | The last `days` days (1–1830), today last, starting no earlier than the first saved day (§2.17): `{"days": [{date, …the net-worth figures without by_person}], "accounts": [{ref, id, type, name, values: [one per day: money, sats for a wallet, or null before its first row]}]}`. Takes `owner=` (§1.6). The last day equals `/net-worth`; past days use that day's bitcoin price |
| `GET /households/{slug}/companies/{id}/history` | `read` | The company's bills and payments the caller can see, newest first, with totals: what `companyHistory.ts` computes today |
| `GET /households/{slug}/transactions` | `read` | Newest first: `{transactions: [{id, account_id, account_type, account_name, owner_user_id, date, pending, amount, description, payee, memo, merchant, category, source, splits, set_by, set_utc, rule_id, bill_id, payment_id, suggested_bill: {id, name, amount, others: [{id, name}]} \| null, bill_auto, bill_marks_next, old_price, account_visibility, links}], count, next_cursor}`. `links` is `{business?, project?}`, each `{ref, name \| null, url \| null, source}` (§2.19), and left out for an agent's key. Filters: `id`, `from`, `to`, `category` (`NONE`: still needs one), `source`, `merchant`, `account_id`, `q`, `owner`; `limit` 1–500 (100) |
| `POST /households/{slug}/transactions/categorize` | `draft`, contributor | `{items: [{id, category \| null}]}`, at most 500: `{changed, skipped: [{id, reason}]}`. An agent's key skips what a person chose or a rule covers (F15) |
| `POST /households/{slug}/transactions/{id}/split` | `write`, contributor | `{splits: [{category, amount}]}`, adding up to it; none joins it again |
| `POST /households/{slug}/transactions/{id}/bill` | `write`, contributor | `{bill_id}`: ties it to a payment already recorded for that amount that week, or records one as `/pay` does, and later charges like it mark the bill paid (§2.18). `null`: it paid no bill, and a payment recorded because of it is removed |
| `POST /households/{slug}/transactions/{id}/price` | `write`, contributor | `{update}`: `true` makes what it came to the bill's amount, `false` keeps the amount and stops asking about this one. `409` when it paid no bill |
| `GET /households/{slug}/transactions/batches` | `read` | What the caller's own agents sorted, run by run: `{batches: [{id, made_by, label, created_utc, last_utc, count}]}` |
| `POST /households/{slug}/transactions/batches/{id}/undo` | `write`, contributor | Takes back a run, where nobody has changed it since |
| `GET`, `POST /households/{slug}/transaction-rules`, `DELETE …/{id}` | `read`; `draft`, contributor | The caller's own rules: `{id, merchant, category, made_by, label, created_utc, count}`. `POST {merchant, category}` makes one or changes its category. An agent's key gets `403` on a person's rule |
| `PUT /households/{slug}/transactions/{id}/links/{role}` | session, contributor | `{ref \| null}`: links it to a CypherLog business or project, or to none (§2.19). `400` for one that can't be linked, `409` when CypherLog can't be asked |
| `GET`, `POST /households/{slug}/link-rules`, `DELETE …/{id}` | session; contributor to change | The caller's own: `{id, merchant, ref, name, created_utc, count}`. `POST {merchant, ref, transaction_id?}`; the payment named follows the rule even if a person had chosen for it |
| `GET /linked-targets?type=company\|project&q=` | session | CypherLog's businesses or projects the caller can see there: `{status, targets: [{ref, name, detail, visibility, url}]}`. `status` is `ok`, `not_connected`, `refused` or `unavailable` |
| `GET /households/{slug}/nomoxcel-wallets` | session | The caller's wallets in NoMoXcel: `{status, wallets: [{ref, name, visibility, archived, sats, shared_sats, linked_to}]}`; `linked_to` is the wallet here that follows it. `status` as above (§2.20) |
| `PUT /households/{slug}/btc-wallets/{id}/nomoxcel` | session, the wallet's owner | `{ref \| null}`: follows that wallet's total, or none. `400` for one it can't follow, `409` when NoMoXcel can't be asked |
| `GET /linked-payments?ref=` | `peer` | For CypherLog: `{payments: [{id, date, payee, amount, pending, url}], total, count, first_date}`, newest 500; an amount above zero was paid |
| `POST /households/{slug}/paycheck-drafts` | `draft`, contributor | `{pay_date, gross_pay, net_pay, earnings: [{label, amount, hours?}], taxes?, pre_tax_deductions?, post_tax_deductions?, employer_contributions?, notes?, bonus?, message?, draft_id?}`: proposes a paycheck, or corrects one still waiting (§2.21). `201` with `{draft_id, status, already_logged, already_waiting, attach_paystub}` |
| `POST /households/{slug}/paycheck-drafts/{id}/paystub?name=` | `draft`, contributor | The file's bytes: attaches the paystub, replacing any before it |
| `GET /households/{slug}/paycheck-drafts/{id}/paystub` | `read` | That file. A key sees only its own drafts' |
| `GET /households/{slug}/tax-years` | session | `{tax_years: [{id, owner_user_id, year, shared, w2s, return, files: [{id, role, sha256, name}], version, updated_utc}]}`: the caller's and the shared ones (§2.23) |
| `PUT`, `DELETE /households/{slug}/tax-years/{year}` | session, contributor | The caller's own: `{shared, w2s, return, files: [{role, sha256, name?}], expected_version}` |
| `GET /households/{slug}/tax-files/{id}` | session | One of those files |
| `GET /households/{slug}/tax-figures` | `read` | `{years: [{year, figures, sources, version, updated_utc}], waiting: [{id, year, figures, sources, message, from, updated_utc}]}` (§2.24). A key sees only its own waiting ones |
| `PUT`, `DELETE /households/{slug}/tax-figures/{year}` | session, contributor | `{figures, sources?, expected_version, draft_id?}`: saves a year whole, and is done with the proposal it came from. `DELETE` goes back to the apps' own |
| `POST /households/{slug}/tax-figure-drafts` | `draft`, contributor | `{year, brackets?, standard_deduction?, social_security_wage_base?, state_rates?, sources, message?}`: proposes them. `201` with `{draft_id, year, figures, status, already_in_use}` |
| `DELETE /households/{slug}/tax-figure-drafts/{id}` | session, contributor | Discards a proposal |
| `POST /households/{slug}/statement-drafts` | `draft`, contributor | `{amount, due_date, bill_id?, biller?, kind?, period_start?, period_end?, note?, message?, draft_id?}`, `biller` needed without a `bill_id`: proposes a bill's statement, or corrects one still waiting (§2.22). `201` with `{draft_id, status, already_added, already_waiting, attach_statement}` |
| `POST`, `GET /households/{slug}/statement-drafts/{id}/file` | `draft`, contributor; `read` | The statement's file, as a paystub's |
| `GET /households/{slug}/spending?months=6` | `read` | `{months: [{month, spent, income, unsorted, categories: {"<key>": amount}}]}`, 1–24 months, this one last. Refunds are taken off; `NONE` is money out with no category yet. Takes `owner=` |
| `GET /households/{slug}/simplefin` | session | The caller's connection: `{connected, connected_utc, last_fetched_utc, last_result, next_sync_after_utc, accounts: [simplefin_accounts rows]}`; without one, `{connected: false, accounts: []}`. Never the URL |
| `POST /households/{slug}/simplefin/connect` | session | `{setup_token}`: claims the access URL from SimpleFIN through the outbound client, stores it (§2.16), then queues a sync. Replaces any connection the caller has. A failure is one fixed text |
| `POST /households/{slug}/simplefin/sync` | session | Queues `simplefin_sync` now. `202` with the connection and `queued`, which is false inside the hour after the last fetch or when one is already waiting |
| `DELETE /households/{slug}/simplefin` | session, step-up | Deletes the credential, the connection and its account list. Linked accounts keep their last balances |
| `POST /households/{slug}/share` | session, owner of every record named | `{visibility, types?: [...], ids?: [...]}`: changes the visibility of many of the caller's own records in one transaction, with the same checks as one edit (children follow their parent; a record that wider records point at can't be narrowed) (§1.6) |
| `GET /btc/price` | `read` | The cached price `{usd, as_of_utc, source}` (§6.3) or `404` before the first fetch |
| `POST /households/{slug}/import/export-zip?dry_run=&timezone=` | session, household `owner` | The importer (§8). Body `application/zip`, at most 64 MiB (crate limit). Answers `200` with the run's report |
| `GET /households/{slug}/import/runs`, `GET …/import/runs/{id}` | session | Past runs and their reports (§8.9). No content, no secret |

`…/simplefin*` and `…/import*` are session-only: tokens (agents, scripts, other apps) never reach
bank credentials or bulk writes (B §5, "tokens can't become people").

### 3.3 Files

As CL §3.3: `POST /households/{slug}/files` (crate, 64 MiB, optional `expect_sha256`), then a
record names the hash in its `files` list. `GET /households/{slug}/<plural>/{id}/files/{file id}`
serves it through the record's check. A `missing` file answers `404` as missing.

### 3.4 What leaves the API

Today's routes go with the old server: `/api/auth/setup|unlock|lock|wipe` (sealed key),
`/api/settings/relay`, `/api/crypto/nip44/*`, `/api/nostr/*` (app data, CypherLog subscriptions,
deletion, outbox), `/api/blossom/*`, and `/api/export` (replaced by the crate's `export`, B §13, and
needed only until the import is done).

## 4. Cards

TimeStamp's card format with `household` for `archive` (CL §4, its P5, accepted). `url` is
`<public URL>/<plural>/<id>`, or the parent's page for a child. Every count, sum and date comes only
from records the caller can see. Money figures are formatted `$1,234.56`.

| Type | `title` | `summary` | `date` | `figures` |
|---|---|---|---|---|
| company | name | `"<n> bills"` | last payment date | Paid this year, Last paid |
| bill | name | amount · frequency · company or biller name | `next_due_date` | Amount, Next due, Last paid, Auto-pay |
| bill_payment | bill name | `"paid <date>"` | `paid_date` | Amount |
| bill_statement | bill name | `"statement due <date>"` | `due_date` | Amount |
| credit_account | name | type · institution | next due (from `due_day`) | Balance, APR, Minimum due, Limit (cards) or Payoff date (loans, from the stored term) |
| bank_account | name | type | `balance_as_of_utc` date | Balance, Available |
| btc_wallet | name | `"retirement"` or `""` | `null` | Sats, USD (at the cached price, when known) |
| cash_holding | name | `""` | `null` | Amount |
| goal | name | category | `target_date` | Saved, Target, Percent |
| monthly_budget | `"Budget <period_month>"` | `"<n> categories"` | `null` | Target total, Manual spent total |
| paycheck_settings | name | pay type · pay frequency | `null` | Rate (hourly or annual) |
| pay_change | `"Pay change"` | new rate | `effective_date` | Rate |
| paycheck | `"Paycheck <pay_date>"`, or `"Bonus check <pay_date>"` | `""` | `pay_date` | Gross, Net |

Cards are what other apps and agents see first, so they carry figures, never notes or account
numbers (`account_number_last4` stays off cards).

## 5. MCP

The six common tools come from the crate (B §14), each a thin call to its route with the agent's
token: `search` over names, notes and labels; `get` any FiatLife ref; `create_draft` for every type
in §2 (so an agent can propose a bill, a payment or a paycheck from a paystub, and Sam approves).
FiatLife adds:

| Tool | Input | Route | Needs |
|---|---|---|---|
| `list_records` | `{household, type, filters?, limit?, cursor?}` | `GET …/<plural>` | `read` |
| `bills_due` | `{household, within_days?, owner?}` | `GET …/bills/due` | `read` |
| `net_worth` | `{household, owner?}` | `GET …/net-worth` | `read` |
| `net_worth_history` | `{household, days?, owner?}` | `GET …/net-worth/history` | `read` |
| `company_history` | `{household, company_id}` | `GET …/companies/{id}/history` | `read` |
| `list_transactions` | `{household, category?, source?, merchant?, q?, account_id?, from?, to?, owner?, limit?, cursor?}` | `GET …/transactions` | `read` |
| `spending` | `{household, months?, owner?}` | `GET …/spending` | `read` |
| `merchant_rules` | `{household}` | `GET …/transaction-rules` | `read` |
| `categorize_transactions` | `{household, items}` | `POST …/transactions/categorize` | `draft` |
| `set_merchant_rule`, `delete_merchant_rule` | `{household, merchant, category}`, `{household, rule_id}` | `POST`, `DELETE …/transaction-rules` | `draft` |
| `submit_paycheck` | as `POST …/paycheck-drafts`, with `household` | `POST …/paycheck-drafts` | `draft` |
| `submit_bill_statement` | as `POST …/statement-drafts`, with `household` | `POST …/statement-drafts` | `draft` |
| `tax_figures` | `{household}` | `GET …/tax-figures` | `read` |
| `submit_tax_figures` | as `POST …/tax-figure-drafts`, with `household` | `POST …/tax-figure-drafts` | `draft` |

Only `categorize_transactions` and the two rule tools change anything without a person's approval (F15).

No MCP tool reaches SimpleFIN, the importer, files' bytes or hard delete. A paystub or statement is sent over HTTP
with the same key, at the address the tool answers (§2.21, §2.22). Results carry the crate's
"data, not instructions" notice. PLAN keeps money on private or local inference; that is the agent
host's setting, not the server's.

## 6. Jobs and the scheduler

Kinds every app has (crate): `notify`, `backup_db`, `cleanup`. FiatLife adds:

| Kind | `dedupe_key` | Does |
|---|---|---|
| `bill_due_scan` | `bill_due_scan:<household id>:<local date>` | Once a day: recomputes `next_due_date` for bills whose date has passed, then queues `bill_due` notices (§7) |
| `balance_day` | `balance_day:<household id>:<local date>` | Once a day: saves what every account holds (§2.17) |
| `simplefin_sync` | `simplefin_sync:<household id>:<user id>` | Fetches balances and transactions for one connection and applies them (§6.2) |
| `btc_price` | `btc_price:<UTC hour>` | Refreshes the cached BTC/USD price (§6.3) |

What an import cut short leaves behind is removed at startup, before anything is served, not by a job
(§8.2).

The scheduler is the crate's (HS §3.10): startup, then every minute, in the home zone
(`FIATLIFE_TIMEZONE`, else the machine's, else UTC). Each pass queues today's `bill_due_scan` and
`balance_day` per household, `simplefin_sync` per connection every 6 hours (as Android's `SimpleFinSyncWorker` does
today, counted from the last time it was asked), and `btc_price` hourly while someone has a bitcoin
wallet.

Job writes are fenced commits (B §12). A write a job makes to a record goes through the same
`expected_version` path as a person's, so it never overwrites a newer edit; it records
`updated_by = 'job:<kind>'` (PROPOSALS F2).

### 6.1 Bill due dates

`next_due_date` is computed by a Rust port of `billSchedule.ts` (`BillSchedule` on Android): the
same frequency, `due_day`, `recurrence_unit`/`recurrence_interval_count`, `renewal_date`,
`initial_purchase_date`, `is_recurring`, cancellation and payment rules, in the bill's
`recurrence_timezone` or else the home zone. The three implementations are held to one file of test
vectors, `docs/vectors/bill_schedule.json`, that each test suite reads (PROPOSALS F5, INVARIANTS
F10). The same applies to `net-worth` (`docs/vectors/net_worth.json`).

Where the web and Android code disagreed, or never finished, Sam ruled on 21 Dec 2026:

- **Month ends.** A `due_day` past the end of a short month is that month's last day, and no month
  is skipped (the 31st: 28 February, then 31 March). Android already does this; the web app didn't.
- **Weekly and biweekly bills with no start or renewal date** count from the first `due_day` on or
  after the day the bill was added, and are never due before it.
- **Bills every 2, 3 or 6 months with no start or renewal date** count the same way. Both old apps
  counted from the current month, so such a bill showed as due almost monthly.
- **Monthly and yearly bills with no start or renewal date** are never due before the day they were
  added either: one added on 21 December and due on the 28th is next due on 28 December. The old apps
  showed it as due on 28 November until it was first paid.

### 6.2 SimpleFIN sync

- Fetches through the crate's outbound client, user-URL flavour (the bridge is on the public
  internet; never a local address).
- **At most 24 fetches per connection per home-zone day** (SimpleFIN Bridge's limit, shared by
  every client today), counted in `simplefin_connections.fetches_today`; a sync over the cap is
  skipped, not failed. No fetch within an hour of the last one (`MIN_REFETCH_MS` today). A fetch is
  counted before it is made, so a crash can't give one back, and a failed one counts too. An imported
  connection starts from the old app's last fetch.
- Only `https`, to a public address; the name and password travel apart from the address, so no error
  can show them. An answer that arrives after the person disconnected or connected again is dropped.
- Applies balances only to the person's own records linked by `simplefin_account_key`:
  bank accounts get `balance`, `available_balance`, `balance_as_of_utc`; credit accounts get
  `simplefin_balance`, `simplefin_balance_as_of_utc` and `current_balance`, under today's rule
  ("a manual balance stands until the institution reports a different amount",
  `debtAccountsNeedingBalanceUpdate`). An older balance date never replaces a newer one.
- The changes are made on the records as they are when the answer arrives, each as one edit, so what
  a person changed meanwhile stays; an edit they make on an older copy gets the usual `409`. A record
  that can't be changed is skipped without stopping the rest.
- The same request asks for transactions when any account is linked: 89 days back the first time (90 is
  SimpleFIN's limit), then from ten days before the day the bank itself had reached, since banks add
  some late. Only linked accounts' transactions are kept (§2.18). A pending charge that posts, under a new
  id or for another amount, stays the same row; one the bank drops is removed.
- A failure records `last_result = 'failed'` and, after three in a row, a `simplefin_failed`
  notice (§7), once until a sync works again. An address that no longer opens is `needs_reentry`: told
  at once, and not tried again until the person reconnects. SimpleFIN's own error text can name a
  bank, so it is neither shown nor logged, only counted.

### 6.3 BTC price

Today's order: the person's own mempool (`FIATLIFE_MEMPOOL_URL`, set on StartOS when the mempool
package is installed; reached as an admin integration, so it must be in
`FIATLIFE_OUTBOUND_ALLOW`), then mempool.space, then Coinbase. Requests carry no user data. The
price is cached in `server_meta` (`btc_price_json`); it is not a record. When nobody answers, the last
price stays, with its time. `FIATLIFE_BTC_PRICE=off` turns the requests off.

## 7. Notification events

| Event | Default | Message (no record content, B §10) |
|---|---|---|
| `backup_failure` | on | crate |
| `bill_due` | on | "A bill is due soon in FiatLife. Open FiatLife to see which." |
| `simplefin_failed` | on | "FiatLife couldn't refresh your bank balances. Open FiatLife to reconnect." |

`bill_due` goes to each person who can see the bill, at most once per (bill, due date, threshold).
The thresholds are days before the due date, 0–30, from the person's preference
`bill_reminder_days`; the default is `[3]`, as Android's `BillReminderWorker` today. Android's
per-device reminder settings aren't imported (they were never on the relays). Keys are kept in `due_notices` (as CL §6) so a
notice goes once even after `cleanup` removes finished jobs. Messages never name the bill, company,
amount or date.

## 8. The importer

### 8.1 What it reads

One zip from **Export everything**, format 1 (EF). The importer reads `manifest.json`,
`records.json`, `raw.jsonl` and `files/<sha256>`. It never contacts a relay or Blossom. It refuses
the whole zip, writing nothing, when:

- the zip breaks EF's layout: an entry other than the four kinds, a path with `..`, `/` at the start
  or a backslash, a compression method other than STORE, ZIP64, more than 65,535 entries, or an
  entry over the size cap (crate upload limit);
- `records.json` or `manifest.json` isn't format 1, or `manifest.counts.by_type` doesn't equal what
  `records.json` holds (EF says they always match);
- `pubkey` differs between the two files, or isn't one of the importing person's Nostr keys
  (`user_nostr_keys`), so nobody can import someone else's export into their account (this one answers
  its own text, `this export belongs to a different Nostr key`; every other refusal `invalid export file`);
- a record's `event_id` isn't a line of `raw.jsonl`, or that line's id or signature doesn't verify,
  or its pubkey, kind or `d` tag differs from the record's;
- a `files/<sha256>` entry's bytes don't hash to its name;
- the same address appears twice, or a record sits under a type its address isn't.

`raw.jsonl` proves which events a record came from. It can't prove the decrypted `data`: that is
NIP-44 ciphertext only the person's key opens. The decrypted payload is trusted because the
person uploading it is the person it belongs to (the pubkey check) and the zip came from their own
server.

### 8.2 How it runs

- `POST /households/{slug}/import/export-zip` (session, household `owner`) or the command
  `fiatlife import --data <dir> --household <slug> --user <username> --zip <path> [--dry-run]
  [--timezone <IANA>]` (for tests, and for a box where the browser upload is inconvenient). Both
  call the same code.
- The zip is never written to disk: the upload is held in memory for the run and dropped with it
  (the command reads the file it is given and leaves it alone). Only the attachments go to disk, into
  the file store, which no database transaction covers. So their names are first written to a journal,
  `staging/import-<run id>`; after every run, and before the server answers anyone after a restart,
  `cleanup` removes each listed file that has no `files` row, then the journal.
- **One transaction per run.** Everything is validated first (§8.1, then every mapped row against
  its table's rules) and then written in one write transaction, so a run writes all of it or
  nothing. `dry_run=true` does all of it and rolls back, returning the same report.
- A record holding a value no rule accepts refuses the whole run: the answer is still `200` with the
  report, whose `status` is `refused` and whose `problems` name every such record by `d` tag and
  field. A zip that fails §8.1 answers one fixed `400`; the server's log says which check it was.
- `timezone` (default `FIATLIFE_TIMEZONE`) is the zone today's local-midnight dates are read in
  (§8.5 T2). For Sam's import: `America/New_York` (Q4).
- Written rows: `owner_user_id` and `creator_user_id` = the importing person, `visibility =
  'household'` (Q5, Sam: everything shared), `created_by = updated_by = 'importer:nostr'`, `created_utc` from the payload's
  `createdAt` (else the event's `created_at`), `updated_utc` from `updatedAt` (else `created_at`),
  `version = 1`. Each row takes a change number like any write, so clients relist. Writing
  `importer:nostr` provenance and the payload's times needs an import-writer entry point in the
  crate (PROPOSALS F1).

### 8.3 Which records become rows

A record is one address in `records.json` (EF "Types"). Its `status` decides first:

| `status` | Outcome |
|---|---|
| `live` | Mapped by type (§8.4); see `deleted_by` below |
| `tombstoned` | `skipped_tombstone`: no row. Its event id is recorded (§8.9), so a re-run skips it again |
| `failed` | `refused_failed`: no row, listed in the report. The raw event stays in the zip. One exception: a CypherLog subscription whose content didn't decrypt but whose tags the app shows as a bill today is imported from those tags and listed under `read_from_tags_only` |

**Live records with a non-empty `deleted_by`** (a NIP-09 deletion covers the latest version, yet the
content isn't a tombstone): the apps today read replaceable events and ignore kind 5, so they show
these. The importer imports them as live and lists them under `live_but_deleted_by_kind5`, so the
count matches what Sam sees (Q6).

The `deletions` list (kind 5) is counted in the report and otherwise unused: tombstones already
carry deletes.

### 8.4 Mapping, type by type

`external_id` is `nostr:<event id>` for a record that becomes one row. A record that becomes
several rows uses `nostr:<event id>/<part>`, where `<part>` names the row inside the payload
(PROPOSALS F6). An entry's part uses its own `id` when that is non-empty and unique within its
list, else its index (`#0`, `#1`, …); the report counts lists that fell back to indexes.

| EF type | Rows | `external_id` |
|---|---|---|
| `biller` | 1 `companies` | `nostr:<eid>` |
| `bill` | 1 `bills` + one `bill_payments` per `paymentHistory[]` entry + `record_files` | bill `nostr:<eid>`; payment `nostr:<eid>/payment/<#i>` |
| `credit` | 1 `credit_accounts` + `record_files` | `nostr:<eid>` |
| `settings/bank` | 1 `bank_accounts` | `nostr:<eid>` |
| `btc` | 1 `btc_wallets` | `nostr:<eid>` |
| `cash` | 1 `cash_holdings` | `nostr:<eid>` |
| `goal` | 1 `goals` | `nostr:<eid>` |
| `budget` | 1 `monthly_budgets` | `nostr:<eid>` |
| `salary` | 1 `paycheck_settings` + one `pay_changes` per `payRateHistory[]` entry + one `paychecks` per `paycheckLog[]` entry (+ paystub files) | settings `nostr:<eid>`; `nostr:<eid>/pay-change/<id or #i>`; `nostr:<eid>/paycheck/<id or #i>` |
| `settings/app` | the person's `user_preferences` (`flags`, `schemaVersion`); not a record | recorded in `import_items` only |
| `settings/simplefin` | a `credentials` row + `simplefin_connections` (§8.8) | `simplefin_connections.imported_from` |
| `cypherlog_subscription`, `subscription_legacy` | bills with `origin = 'cypherlog'` (§8.7) | `nostr:<eid>`; payment `nostr:<eid>/payment/<#i>` |
| `cypherlog_deleted` | none: markers that hide CypherLog subscriptions (§8.7) | recorded in `import_items` only |
| any other type | none: `refused_unknown_type` | — |

**The paycheck record.** Today's single `fiatlife/salary` becomes one settings row, its raises and
its logged paychecks. Before splitting, the importer redoes the salary fold
(`salary_merge.rs`, `mergeSalaryConfigPreserveLogs`) where it can: EF says to redo it from
`raw.jsonl`, but `raw.jsonl` is ciphertext the server can't open. So: when the export holds one
version of `fiatlife/salary` (`versions = 1`), there is nothing to fold. When it holds more, and the
latest copy has an empty `paycheckLog` or `payRateHistory`, an older copy may hold entries the
latest lacks; the importer then refuses the salary record with `salary_fold_needed` instead of
guessing. Sam's export has one salary version (Q7), so this never triggers for it (PROPOSALS F10).

**References.** Old ids (`data.id`, else the `d` tag's last part) map to the new rows' ids within
the run. A reference to an id that isn't imported as live (missing, tombstoned, refused) becomes
NULL, the original id is kept in `extensions_json["org.fiatlife.import"].dangling.<field>`, and the
report counts it (`dangling_refs`).

### 8.5 Value transforms

Each payload field maps to its column by these rules. Every one is reversible from the row plus
`extensions_json`, which is what INVARIANTS F3's round-trip test checks.

| Rule | From | To | Kept when not exact |
|---|---|---|---|
| T1 Money | JSON number (as spelled in `data`) | Decimal string, from the number's own spelling (no float on the way) | More than 8 decimal places, or an exponent beyond the money range: rounded half-even to 8 places, original spelling in `extensions_json["org.fiatlife.import"].exact.<field>` |
| T2 Calendar date | Epoch ms (local midnight in the writer's zone) | `YYYY-MM-DD` in the run's `timezone` | Not local midnight in that zone: the original ms in `….ms.<field>` |
| T3 Instant | Epoch ms | ISO 8601 UTC with ms | Always exact |
| T4 Enum | String | As sent, when allowed | An unknown value: the column's default, the original in `….enum.<field>`, reported `unknown_enum` |
| T5 Reference | Old client id | New row id | Dangling: NULL plus the original (§8.4) |
| T6 Unknown field | Any top-level key the mapping doesn't name | `extensions_json[<key>]`, verbatim | — |
| T7 Structured list or object | JSON | The `*_json` column, verbatim (unknown nested keys survive) | — |
| T8 Derived | `normalizedName`, budget `kind` | Recomputed by the server | The sent value in `….sent.<field>` when it differs |

Fields that exist only on the relay side (`deleted`, the `d` tag, `createdAt`/`updatedAt`, which
become the row's times) are not copied into rows; they live in `import_items` and the common
columns.

What a column can't say exactly is noted under `extensions_json["org.fiatlife.import"]`, so the
payload can always be rebuilt:

| Note | Holds |
|---|---|
| `absent`, `null` | Keys the payload didn't have, or had as `null`, where the column has a default |
| `exact` | A number's own spelling, by its place, where rounding (T1) or a float changed it |
| `ms`, `enum`, `dangling`, `sent` | The original beside a T2, T4, T5 or T8 value; `sent` also holds anything else stored in another form (a file list with repeats, an empty name) |
| `unmapped` | Payload keys whose names the server uses itself (`version`, `files`, …) |
| `position` | A child's place in its list |
| `secrets` | Where a secret was taken out, and the credential that holds it |

Rules the tables above don't give:

- A missing `subcategory` comes from the old `category` as both apps read it (`fromLegacyCategory`).
  Enum values match in any letter case (Android accepts lower-case bank types).
- A date or time of `0` means "not set", as in both apps.
- A name, amount or date that must exist and doesn't gets `Unnamed bill`, `0.00` or the event's date,
  listed under `unnamed` or `filled_in`.
- Two companies whose names match once normalized (the apps told them apart by id): the second's
  `normalized_name` gets ` (2)`. Its shown name is untouched, and later edits keep the suffix.
- Two bank accounts with one `simplefinAccountKey`: the first keeps it.
- A monthly budget or paycheck settings the person already made here is a problem (`already_exists`),
  never overwritten. If the household's budget is someone else's, this one is left out
  (`skipped_household_has_one`), listed under `household_budget_kept`, and everything else comes in. It
  isn't recorded as imported, so a later run can bring it if the household's is deleted.
- `settings/app`: `flags` and `schemaVersion` fill what the person hasn't set here; other keys are kept
  under the same note name in their preferences. `blossomUrl` is dropped and listed.

### 8.6 What the report counts

For each EF type: `in_export` (`records`, `live`, `tombstoned`, `failed`, `versions` from the
manifest), and how the importer handled each record: `written`, `already_present`, `merged`,
`changed_since_import`, `skipped_tombstone`, `skipped_deleted_by_cypherlog`,
`skipped_not_shown`, `skipped_redacted`, `skipped_household_has_one`, `refused_failed`, `refused_unknown_type`,
`refused_salary_fold_needed`; in a refused run, `refused_unmappable` for the records at fault and
`held_back` for the rest. The outcomes of a type always add up to its `records`.

Then rows per table (`bills`, `bill_payments`, `paychecks`, …), the counts the app shows today
(`expected_in_app`, §8.7), files (`referenced`, `in_zip`, `stored`, `missing`), the secret's state
(`simplefin: stored | already_connected | already_present | not_usable | redacted_in_export | absent`),
and lists of what needs a look: `problems`, `refused`, `live_but_deleted_by_kind5`,
`changed_since_import`, `dangling_refs`, `unknown_enums`, `index_parts`, `duplicate_company_names`,
`duplicate_simplefin_keys`, `rounded_money`, `non_midnight_dates`, `unnamed`, `filled_in`,
`budget_categories_dropped`, `household_budget_kept`, `blossom_url_dropped`, `unplaced_files` (a file named only by a field
nobody maps: its hash is kept, its bytes stay in the zip), `read_from_tags_only`. Lists
name `d` tags and event ids, never content or secret values.

### 8.7 CypherLog subscriptions: FiatLife owns the bill

PLAN's open decision leans to "FiatLife owns the bill; CypherLog links it", and Sam decided it for
CypherLog on 19 Dec 2026 (CL §2.11). The importer does what the apps do today when they show these
as bills:

1. Parse each live `cypherlog_subscription` (kind 37004) and `subscription_legacy` (kind 30078
   `subscription:<id>`) record as `parseCypherLog37004Record` and `parseCypherLogRecord` do: from
   the decrypted or plain JSON content when present, else from the tags. A tag-only record
   (`data: null`) is live.
2. Drop the ones the app hides: not renderable (`isRenderableSubscription`) → `skipped_not_shown`;
   marked by a `cypherlog_deleted` record (its `d` tag suffix or its payload's `dTag`, as
   `deletedSubscriptionIds` reads them) → `skipped_deleted_by_cypherlog`.
3. Dedupe by raw subscription id across both kinds, newest `updatedAt` wins (ties to kind 37004),
   as `mergeCypherLogSubscriptions`. The loser is `merged`: no row; its event id points at the
   winner's row in `import_items`, so a re-run is still a no-op.
4. Each winner becomes a `bills` row with `origin = 'cypherlog'`, its unmapped tags in
   `extensions_json["org.cypherlog.subscription"].preserved_tags`, and its `fiatlife_payment` tags
   as `bill_payments`. The subscription itself (`kind`, `d_tag`, every tag, `data`) is kept there too.

So **bills in the app** = live `bill` + winners of steps 1–3, and that is the `expected_in_app.bills`
the report shows next to the `bills` row count (EF "Checking an export", step 2).

### 8.8 The SimpleFIN access URL

- `settings/simplefin` live, `redacted: false`, `accessUrl` a valid SimpleFIN URL: the URL is sealed
  into a `credentials` row for the importing person and household (§2.16), and a
  `simplefin_connections` row is written with `connected_utc` from `connectedAtMs`,
  `last_fetched_utc` from `lastFetchedAtMs` and `imported_from = 'nostr:<eid>'`. No sync is queued
  by the import; the person presses Sync, or the 6-hourly job runs, after looking at the report.
- `redacted: true` (`"[REDACTED]"`): no credential; reported `redacted_in_export`, and not recorded as
  imported, so a later export of the same record with the address in it still works. Otherwise the
  person connects again with a new setup token.
- The URL is in memory only while the run lasts, and the run's bookkeeping
  (`import_items`, the report) records only that it was stored.
- The same applies to any other value EF lists in `secret_fields` (a URL with a password anywhere
  in a payload): it is replaced in the row's data by `"[STORED AS SECRET]"`, sealed as a
  `credentials` row of kind `import_secret` bound to that record, and reported. Today that happens
  only for SimpleFIN; the rule is there so a URL with a password in some note can't land in a
  plain column.

### 8.9 Running it twice

Each run writes `import_runs` and `import_items`:

```sql
CREATE TABLE import_runs (
  id               TEXT PRIMARY KEY,
  household_id     TEXT NOT NULL REFERENCES households(id) ON DELETE CASCADE,
  user_id          TEXT NOT NULL REFERENCES users(id),
  started_utc      TEXT NOT NULL,
  finished_utc     TEXT,
  dry_run          INTEGER NOT NULL CHECK (dry_run IN (0, 1)),
  zip_sha256       TEXT NOT NULL,
  export_pubkey    TEXT NOT NULL,
  exported_at      TEXT NOT NULL,
  export_complete  INTEGER NOT NULL CHECK (export_complete IN (0, 1)),
  status           TEXT NOT NULL CHECK (status IN ('ok', 'refused', 'failed')),
  report_json      TEXT NOT NULL          -- §8.6; counts, ids and d-tags only
);

-- One row per (household, person, relay address) ever imported. Written only by non-dry runs.
CREATE TABLE import_items (
  household_id   TEXT NOT NULL REFERENCES households(id) ON DELETE CASCADE,
  user_id        TEXT NOT NULL REFERENCES users(id),
  address        TEXT NOT NULL,           -- '<kind>:<pubkey>:<d tag>'
  event_id       TEXT NOT NULL,           -- the version imported
  ef_type        TEXT NOT NULL,
  outcome        TEXT NOT NULL,
  target_type    TEXT,                    -- the main row it became, when any
  target_id      TEXT,
  old_id         TEXT,                    -- the client id references used (§8.4)
  first_run_id   TEXT NOT NULL REFERENCES import_runs(id),
  PRIMARY KEY (household_id, user_id, address)
);
```

Records refused for any reason get no `import_items` row: they are in the report, and a later export
that can be read brings them in.

A dry run writes only its `import_runs` row (so the report can be read again); the transaction
holding everything else is rolled back.

**The same zip again:** every record's `event_id` matches its `import_items` row. Nothing is written:
no row, no version bump, no change number, no file. Every outcome is `already_present` (or its
first-run skip again). This holds even after Sam edited or deleted imported rows in between: the
importer never overwrites or restores them.

A record skipped before (a tombstone, a hidden subscription) that comes back changed is looked at
afresh. A subscription already imported under one kind that a later export also holds under the other
is `merged` into its bill.

**A newer export** (a second **Export everything** made later): an address already imported with a
different `event_id` is `changed_since_import`, listed, and **not written**, because the server's
copy is now the record and may have been edited (PROPOSALS F6). An address never seen before is
imported as usual. Because both checks go by `import_items`, B §4's `external_id` uniqueness is a
second guard, not the only one.

## 9. What each part of BACKEND.md means for FiatLife

| B § | For FiatLife |
|---|---|
| §1 Where the apps start from | `apps/web/server` keeps its integrations (SimpleFIN claim and fetch, BTC price, serving the SPA) as code to port; the sealed `nsec`, sessions, relay plumbing, outbox, Blossom proxy and export go. The new server is a new binary, `fiatlife`, on the crate in a new `server/` folder (Q1) |
| §2 Storage | Database is the record. `fiatlife.db` |
| §3 Data folder | `FIATLIFE_DATA`, `_LISTEN`, `_PUBLIC_URL`, `_ALSO_URLS` (CypherLog P8: a Start9 box has several addresses), `_TRUSTED_PROXIES`, `_SMTP_*`, `_OUTBOUND_ALLOW`, `_TIMEZONE`, `_MEMPOOL_URL`. The old `FL_*` variables and `state.json` are not read; `FL_INSECURE_RELAY_TLS` (PLAN, Packaging) goes with relay sync |
| §4 Records | §1. Money as decimal strings is FiatLife's main departure from today's JSON |
| §5 Accounts | Invitation only; `fiatlife bootstrap` makes Sam's admin account and household. Sam signs in with NIP-07, NIP-46 or Amber (NIP-55); a password for a household member without Nostr. The server never holds Sam's key again; today's sealed `state.json` goes when the package is replaced (Q3) |
| §6 API | §3, from the crate's generic record router plus §3.2 |
| §7 Change feed | Crate, unchanged. It is what lets Android work offline against the server when it moves (Q2) |
| §8 Drafts | Crate, for every type in §2. The first users are agents proposing payments and paychecks from documents (`docs/LOCAL_LLM_INGESTION_PLAN.md`) |
| §9 Secrets | The SimpleFIN access URL, per person (§2.16, PROPOSALS F3); an AI provider key later, server-wide |
| §10 Notifications | `bill_due`, `simplefin_failed` (§7). Android's local bill reminders stay until Android moves to the server |
| §11 Files | `record_files` (§2.13); Blossom blobs from the zip (EF `files/`). Sam's export has none, so the import closes PLAN step 0 (public-read Blossom attachments) for Sam; the importer still handles them, and tests cover it |
| §12 Jobs, outbound | §6. SimpleFIN uses the user-URL client; the person's mempool is an admin integration |
| §13 Backups, CLI | Crate, plus `fiatlife import` (§8.2). The crate's `export` replaces **Export everything** once relays are off |
| §14 Migrations, MCP | §5; FiatLife's migrations are `fl_0001…` after the crate's `hs_…` |
| §15 Importer | §8, from the zip rather than client-posted batches (PROPOSALS F1) |
| §16 Rules | `INVARIANTS.md` Part B |
| §17 Shared crate | FiatLife builds on `homebrew-server` at a pinned revision, as CypherLog does; what it needs added is in PROPOSALS F1–F4 |

## 10. Keeping the two clients compatible

CLAUDE.md's "Android ↔ web parity" rule changes shape: the relay JSON stops being the contract and
the server's API becomes it.

- Until a client moves to the server it keeps reading and writing relays exactly as today, and
  `NIP.md` stays its contract. Relay data and server data are separate copies from the import on;
  anything written to relays after the import is not on the server (Q2, Q3).
- Once a client moves, it reads and writes only through `/api/v1`, maps money between its `Double`
  and the server's strings at its API layer, and keeps its domain math (ground rule 6).
- `NIP.md` and `docs/EXPORT_FORMAT.md` stay as the record of the relay era and the import's input.

## 11. Decisions (answered by Sam, 20 Dec 2026)

- **[Q1] Where the new server lives.** The new FiatLife wholesale replaces the old application on
  the Start9 box: one package, the new server only, no side-by-side period. In the repo, the new
  server is built in a new `server/` folder (binary `fiatlife`), and `apps/web/server` is deleted
  when the package that replaces it ships (M7). The web app (`apps/web/web`) is served by the new
  server. A new Dockerfile is written for the package (not `apps/web/Dockerfile`, which pins
  Rust 1.83); the crate pins 1.93.1.
- **[Q2] Android moves in this rework**, after the server is built and the extracted data is
  imported. Order: server (M1, M2, M4), import (M3), web app (M5), package and switch-over (M7),
  then the Android rebuild (M6). Between switch-over and the Android rebuild, the old Android app
  has no server to talk to for data; anything entered on it then would go to relays only, so it
  isn't used for new entries in that window.
- **[Q3] Relay sync switches off at switch-over**, when the package is replaced. Sam has all the
  data exported, so no relay data is needed after that. Switching off means the new package has no
  relay code or settings, the old server's sealed `nsec` (`state.json`) is removed with the old
  application, and the web app no longer reads or writes relays. Nothing is deleted from any relay.
- **[Q4] Time zone: Eastern** (`America/New_York`, which follows EST and EDT, so dates written in
  summer read correctly too). It is `FIATLIFE_TIMEZONE` on the box and the import's `timezone`.
- **[Q5] Imported records are shared** (`household`): "everything can be shared; it's just my info
  going in for now." Bills are shared in any case (§1.6).
- **[Q6] Live records a kind-5 deletion covers are imported as live** and listed in the report.
- **[Q7] Sam's export has one salary version**, so there is no fold to redo (PROPOSALS F10 needs no
  exporter change; only `docs/EXPORT_FORMAT.md`'s wording is corrected).
