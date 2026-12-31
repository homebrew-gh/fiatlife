//! FiatLife's tables (SCHEMA.md §2). The crate's own tables (accounts, files, links, jobs, …)
//! come from `homebrew-server`'s migrations, which always run first.

use homebrew_server::db::Migration;

/// B §4's common columns, in the crate's order (SCHEMA §1.1).
macro_rules! record_columns {
    () => {
        "
  id               TEXT PRIMARY KEY,
  household_id     TEXT NOT NULL REFERENCES households(id) ON DELETE CASCADE,
  owner_user_id    TEXT NOT NULL REFERENCES users(id),
  visibility       TEXT NOT NULL CHECK (visibility IN ('private', 'household')),
  version          INTEGER NOT NULL DEFAULT 1,
  change_seq       INTEGER NOT NULL,
  created_utc      TEXT NOT NULL,
  updated_utc      TEXT NOT NULL,
  deleted_utc      TEXT,
  created_by       TEXT NOT NULL,
  updated_by       TEXT NOT NULL,
  external_id      TEXT,
  extensions_json  TEXT NOT NULL DEFAULT '{}',
  creator_user_id  TEXT NOT NULL REFERENCES users(id),"
    };
}

/// The three indexes every record table has (SCHEMA §1.1).
macro_rules! record_indexes {
    ($t:literal) => {
        concat!(
            "CREATE UNIQUE INDEX idx_", $t, "_external_id ON ", $t, " (household_id, creator_user_id, external_id)
  WHERE external_id IS NOT NULL AND deleted_utc IS NULL;
CREATE UNIQUE INDEX idx_", $t, "_change_seq ON ", $t, " (change_seq);
CREATE INDEX idx_", $t, "_list ON ", $t, " (household_id, deleted_utc, created_utc DESC, id DESC);
"
        )
    };
}

pub const MIGRATIONS: &[Migration] = &[Migration {
    id: "fiatlife_0001",
    sql: concat!(
        "CREATE TABLE companies (", record_columns!(), "
  name             TEXT NOT NULL CHECK (length(trim(name)) BETWEEN 1 AND 200),
  normalized_name  TEXT NOT NULL,
  linked_bill_id   TEXT REFERENCES bills(id),
  is_archived      INTEGER NOT NULL DEFAULT 0 CHECK (is_archived IN (0, 1))
);
", record_indexes!("companies"), "
CREATE UNIQUE INDEX idx_companies_name ON companies (household_id, owner_user_id, normalized_name)
  WHERE deleted_utc IS NULL;
",
        "CREATE TABLE bills (", record_columns!(), "
  name                        TEXT NOT NULL CHECK (length(trim(name)) BETWEEN 1 AND 200),
  amount                      TEXT NOT NULL,
  subcategory                 TEXT NOT NULL CHECK (subcategory IN ('MORTGAGE_RENT','HOME_INSURANCE','INTERNET','PHONE','HOA',
    'PROPERTY_TAX','ELECTRIC','GAS_HEATING','WATER_SEWER','TRASH',
    'CAR_PAYMENT','CAR_INSURANCE','GAS_FUEL','CREDIT_CARD','STUDENT_LOAN',
    'OTHER_LOAN','EDUCATION','FINANCE','FOOD','GAMING',
    'HEALTH_WELLNESS','SUB_HOME','MUSIC','NEWS_MEDIA','PET_CARE',
    'TRAVEL','SHOPPING','SOFTWARE','STREAMING','FIREARM',
    'VEHICLE','OTHER_SUBSCRIPTION','GYM_FITNESS','MEDICAL','GROCERIES',
    'CHILDCARE','PET','OTHER')),
  legacy_category             TEXT,
  frequency                   TEXT NOT NULL DEFAULT 'MONTHLY' CHECK (frequency IN
                                ('WEEKLY','BIWEEKLY','MONTHLY','BIMONTHLY','QUARTERLY','SEMIANNUALLY','ANNUALLY')),
  due_day                     INTEGER NOT NULL DEFAULT 1 CHECK (due_day BETWEEN 1 AND 31),
  auto_pay                    INTEGER NOT NULL DEFAULT 0 CHECK (auto_pay IN (0, 1)),
  renewal_date                TEXT,
  initial_purchase_date       TEXT,
  recurrence_unit             TEXT CHECK (recurrence_unit IS NULL OR recurrence_unit IN ('DAY','WEEK','MONTH','YEAR')),
  recurrence_interval_count   INTEGER NOT NULL DEFAULT 1 CHECK (recurrence_interval_count >= 1),
  recurrence_timezone         TEXT,
  is_recurring                INTEGER NOT NULL DEFAULT 1 CHECK (is_recurring IN (0, 1)),
  rate_valid_until            TEXT,
  is_cancelled                INTEGER NOT NULL DEFAULT 0 CHECK (is_cancelled IN (0, 1)),
  cancelled_utc               TEXT,
  status_history_json         TEXT NOT NULL DEFAULT '[]',
  account_name                TEXT,
  notes                       TEXT,
  is_paid                     INTEGER NOT NULL DEFAULT 0 CHECK (is_paid IN (0, 1)),
  last_paid_date              TEXT,
  credit_card_details_json    TEXT,
  company_id                  TEXT REFERENCES companies(id),
  biller_name                 TEXT,
  credit_account_id           TEXT REFERENCES credit_accounts(id),
  pay_from_bank_account_id    TEXT REFERENCES bank_accounts(id),
  pay_from_credit_account_id  TEXT REFERENCES credit_accounts(id),
  origin                      TEXT NOT NULL DEFAULT 'fiatlife' CHECK (origin IN ('fiatlife', 'cypherlog')),
  person_user_id              TEXT REFERENCES users(id),
  coverage                    TEXT NOT NULL DEFAULT 'none' CHECK (coverage IN ('none', 'full', 'partial')),
  covered_amount              TEXT,
  covered_by                  TEXT,
  next_due_date               TEXT,
  CHECK (visibility = 'household'),
  CHECK ((coverage = 'partial') = (covered_amount IS NOT NULL))
);
", record_indexes!("bills"), "
CREATE INDEX idx_bills_due ON bills (household_id, next_due_date) WHERE deleted_utc IS NULL;
",
        "CREATE TABLE bill_payments (", record_columns!(), "
  bill_id     TEXT NOT NULL REFERENCES bills(id) ON DELETE CASCADE,
  paid_date   TEXT NOT NULL,
  amount      TEXT NOT NULL,
  note        TEXT
);
", record_indexes!("bill_payments"), "
CREATE INDEX idx_bill_payments_bill ON bill_payments (bill_id, paid_date DESC);
",
        "CREATE TABLE credit_accounts (", record_columns!(), "
  name                         TEXT NOT NULL CHECK (length(trim(name)) BETWEEN 1 AND 200),
  account_type                 TEXT NOT NULL DEFAULT 'OTHER' CHECK (account_type IN
                                 ('CREDIT_CARD','MORTGAGE','CAR_LOAN','STUDENT_LOAN','PERSONAL_LOAN','HELOC','RETIREMENT_LOAN','OTHER')),
  institution                  TEXT,
  account_number_last4         TEXT CHECK (account_number_last4 IS NULL OR length(account_number_last4) <= 4),
  apr                          REAL NOT NULL DEFAULT 0,
  standard_apr                 REAL,
  promotional_apr              REAL,
  promotional_apr_end_date     TEXT,
  promotion_applies_to         TEXT CHECK (promotion_applies_to IS NULL OR promotion_applies_to IN ('PURCHASES','BALANCE_TRANSFER','BOTH')),
  deferred_interest            INTEGER NOT NULL DEFAULT 0 CHECK (deferred_interest IN (0, 1)),
  current_balance              TEXT NOT NULL DEFAULT '0',
  statement_balance_as_of_utc  TEXT,
  statement_amount_due         TEXT,
  due_day                      INTEGER NOT NULL DEFAULT 1 CHECK (due_day BETWEEN 1 AND 31),
  credit_limit                 TEXT NOT NULL DEFAULT '0',
  minimum_payment_type         TEXT NOT NULL DEFAULT 'PERCENT_OF_BALANCE'
                                 CHECK (minimum_payment_type IN ('FIXED','PERCENT_OF_BALANCE','FULL_BALANCE')),
  minimum_payment_value        REAL NOT NULL DEFAULT 2.0,
  original_principal           TEXT NOT NULL DEFAULT '0',
  term_months                  INTEGER CHECK (term_months IS NULL OR term_months > 0),
  monthly_payment_amount       TEXT,
  start_date                   TEXT,
  end_date                     TEXT,
  annual_fee_amount            TEXT NOT NULL DEFAULT '0',
  annual_fee_renewal_date      TEXT,
  annual_fee_frequency         TEXT NOT NULL DEFAULT 'ANNUALLY',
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
  simplefin_account_key        TEXT,
  simplefin_balance            TEXT,
  simplefin_balance_as_of_utc  TEXT,
  joint INTEGER NOT NULL DEFAULT 0 CHECK (joint IN (0, 1))
);
", record_indexes!("credit_accounts"), "
",
        "CREATE TABLE bank_accounts (", record_columns!(), "
  name                   TEXT NOT NULL CHECK (length(trim(name)) BETWEEN 1 AND 200),
  account_type           TEXT NOT NULL DEFAULT 'CHECKING' CHECK (account_type IN ('CHECKING','SAVINGS','RETIREMENT','INVESTMENT')),
  balance                TEXT,
  available_balance      TEXT,
  balance_as_of_utc      TEXT,
  simplefin_account_key  TEXT,
  joint INTEGER NOT NULL DEFAULT 0 CHECK (joint IN (0, 1))
);
", record_indexes!("bank_accounts"), "
CREATE UNIQUE INDEX idx_bank_accounts_simplefin ON bank_accounts (household_id, owner_user_id, simplefin_account_key)
  WHERE simplefin_account_key IS NOT NULL AND deleted_utc IS NULL;
",
        "CREATE TABLE btc_wallets (", record_columns!(), "
  name        TEXT NOT NULL CHECK (length(trim(name)) BETWEEN 1 AND 200),
  sats        INTEGER NOT NULL DEFAULT 0 CHECK (sats >= 0),
  retirement  INTEGER NOT NULL DEFAULT 0 CHECK (retirement IN (0, 1)),
  notes       TEXT,
  joint INTEGER NOT NULL DEFAULT 0 CHECK (joint IN (0, 1))
);
", record_indexes!("btc_wallets"), "
",
        "CREATE TABLE cash_holdings (", record_columns!(), "
  name    TEXT NOT NULL CHECK (length(trim(name)) BETWEEN 1 AND 200),
  amount  TEXT NOT NULL DEFAULT '0',
  notes   TEXT,
  joint INTEGER NOT NULL DEFAULT 0 CHECK (joint IN (0, 1))
);
", record_indexes!("cash_holdings"), "
",
        "CREATE TABLE goals (", record_columns!(), "
  name                  TEXT NOT NULL CHECK (length(trim(name)) BETWEEN 1 AND 200),
  category              TEXT NOT NULL DEFAULT 'GENERAL_SAVINGS' CHECK (category IN
                          ('EMERGENCY_FUND','RETIREMENT','HOUSE_DOWN_PAYMENT','CAR_PURCHASE','VACATION','WEDDING',
                           'EDUCATION','DEBT_PAYOFF','GENERAL_SAVINGS','INVESTMENT','HOME_IMPROVEMENT','MEDICAL','OTHER')),
  target_amount         TEXT NOT NULL DEFAULT '0',
  current_amount        TEXT NOT NULL DEFAULT '0',
  monthly_contribution  TEXT NOT NULL DEFAULT '0',
  target_date           TEXT,
  notes                 TEXT,
  color                 TEXT NOT NULL DEFAULT '#4CAF50' CHECK (color GLOB '#[0-9A-Fa-f][0-9A-Fa-f][0-9A-Fa-f][0-9A-Fa-f][0-9A-Fa-f][0-9A-Fa-f]'),
  joint INTEGER NOT NULL DEFAULT 0 CHECK (joint IN (0, 1))
);
", record_indexes!("goals"), "
",
        "CREATE TABLE monthly_budgets (", record_columns!(), "
  period_month         TEXT NOT NULL CHECK (period_month GLOB '[0-9][0-9][0-9][0-9]-[0-1][0-9]'),
  categories_json      TEXT NOT NULL DEFAULT '[]'
);
", record_indexes!("monthly_budgets"), "
CREATE UNIQUE INDEX idx_monthly_budgets_one ON monthly_budgets (household_id)
  WHERE deleted_utc IS NULL;
",
        "CREATE TABLE paycheck_settings (", record_columns!(), "
  name                       TEXT NOT NULL DEFAULT 'My Salary',
  pay_type                   TEXT NOT NULL DEFAULT 'HOURLY' CHECK (pay_type IN ('HOURLY','SALARY')),
  hourly_rate                TEXT NOT NULL DEFAULT '0',
  annual_salary              TEXT NOT NULL DEFAULT '0',
  standard_hours_per_period  REAL NOT NULL DEFAULT 80,
  overtime_hours             REAL NOT NULL DEFAULT 0,
  overtime_multiplier        REAL NOT NULL DEFAULT 1.5,
  pay_frequency              TEXT NOT NULL DEFAULT 'BIWEEKLY' CHECK (pay_frequency IN ('WEEKLY','BIWEEKLY','SEMIMONTHLY','MONTHLY')),
  filing_status              TEXT NOT NULL DEFAULT 'SINGLE' CHECK (filing_status IN
                               ('SINGLE','MARRIED_FILING_JOINTLY','MARRIED_FILING_SEPARATELY','HEAD_OF_HOUSEHOLD')),
  state                      TEXT,
  county                     TEXT,
  allowances                 INTEGER NOT NULL DEFAULT 0 CHECK (allowances >= 0),
  pre_tax_deductions_json    TEXT NOT NULL DEFAULT '[]',
  post_tax_deductions_json   TEXT NOT NULL DEFAULT '[]',
  direct_deposits_json       TEXT NOT NULL DEFAULT '[]',
  tax_overrides_json         TEXT NOT NULL DEFAULT '{}',
  first_payday_of_year       TEXT
);
", record_indexes!("paycheck_settings"), "
CREATE UNIQUE INDEX idx_paycheck_settings_one ON paycheck_settings (household_id, owner_user_id)
  WHERE deleted_utc IS NULL;
",
        "CREATE TABLE pay_changes (", record_columns!(), "
  paycheck_settings_id       TEXT NOT NULL REFERENCES paycheck_settings(id) ON DELETE CASCADE,
  effective_date             TEXT NOT NULL,
  pay_type                   TEXT CHECK (pay_type IS NULL OR pay_type IN ('HOURLY','SALARY')),
  hourly_rate                TEXT,
  annual_salary              TEXT,
  standard_hours_per_period  REAL,
  note                       TEXT
);
", record_indexes!("pay_changes"), "
CREATE INDEX idx_pay_changes_settings ON pay_changes (paycheck_settings_id, effective_date);
",
        "CREATE TABLE paychecks (", record_columns!(), "
  paycheck_settings_id         TEXT NOT NULL REFERENCES paycheck_settings(id) ON DELETE CASCADE,
  pay_date                     TEXT NOT NULL,
  gross_pay                    TEXT NOT NULL,
  net_pay                      TEXT NOT NULL,
  total_taxes                  TEXT,
  total_pre_tax_deductions     TEXT,
  total_post_tax_deductions    TEXT,
  overtime_hours               REAL,
  notes                        TEXT,
  earnings_json                TEXT NOT NULL DEFAULT '[]',
  taxes_json                   TEXT NOT NULL DEFAULT '[]',
  pre_tax_deductions_json      TEXT NOT NULL DEFAULT '[]',
  post_tax_deductions_json     TEXT NOT NULL DEFAULT '[]',
  employer_contributions_json  TEXT NOT NULL DEFAULT '[]',
  auto_generated               INTEGER NOT NULL DEFAULT 0 CHECK (auto_generated IN (0, 1))
);
", record_indexes!("paychecks"), "
CREATE INDEX idx_paychecks_settings ON paychecks (paycheck_settings_id, pay_date DESC);
",
        "CREATE TABLE record_files (
  id            TEXT PRIMARY KEY,
  household_id  TEXT NOT NULL REFERENCES households(id) ON DELETE CASCADE,
  record_type   TEXT NOT NULL,
  record_id     TEXT NOT NULL,
  role          TEXT NOT NULL CHECK (role IN ('attachment', 'statement', 'paystub')),
  sha256        TEXT NOT NULL CHECK (length(sha256) = 64),
  status        TEXT NOT NULL DEFAULT 'stored' CHECK (status IN ('stored', 'missing')),
  name          TEXT,
  mime          TEXT,
  bytes         INTEGER,
  meta_json     TEXT NOT NULL DEFAULT '{}',
  position      INTEGER NOT NULL DEFAULT 0,
  created_utc   TEXT NOT NULL,
  created_by    TEXT NOT NULL
);
CREATE INDEX idx_record_files_record ON record_files (record_id);
CREATE UNIQUE INDEX idx_record_files_once ON record_files (record_id, role, sha256);
",
        "CREATE TABLE simplefin_connections (
  household_id        TEXT NOT NULL REFERENCES households(id) ON DELETE CASCADE,
  user_id             TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  credential_id       TEXT NOT NULL REFERENCES credentials(id) ON DELETE CASCADE,
  connected_utc       TEXT NOT NULL,
  last_fetched_utc    TEXT,
  last_result         TEXT CHECK (last_result IS NULL OR last_result IN ('ok', 'failed', 'needs_reentry')),
  fetches_today       INTEGER NOT NULL DEFAULT 0,
  fetch_day           TEXT,
  imported_from       TEXT,
  PRIMARY KEY (household_id, user_id)
);
",
        "CREATE TABLE simplefin_accounts (
  household_id        TEXT NOT NULL REFERENCES households(id) ON DELETE CASCADE,
  user_id             TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  account_key         TEXT NOT NULL,
  name                TEXT,
  institution         TEXT,
  balance             TEXT,
  available_balance   TEXT,
  balance_date_utc    TEXT,
  seen_utc            TEXT NOT NULL,
  PRIMARY KEY (household_id, user_id, account_key)
);
",
        "
-- Notices already queued (SCHEMA §7): a notice goes once per key, even after old jobs are pruned.
CREATE TABLE due_notices (
  key          TEXT PRIMARY KEY,
  household_id TEXT NOT NULL REFERENCES households(id) ON DELETE CASCADE,
  created_utc  TEXT NOT NULL
);
"
    ),
}, Migration {
    id: "fiatlife_0002",
    sql: "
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
",
}, Migration {
    id: "fiatlife_0003",
    // When SimpleFIN was last asked (whatever came of it), and failures in a row.
    sql: "
ALTER TABLE simplefin_connections ADD COLUMN last_attempt_utc TEXT;
ALTER TABLE simplefin_connections ADD COLUMN failures INTEGER NOT NULL DEFAULT 0;
",
}, Migration {
    id: "fiatlife_0004",
    // What each account held at the end of each day (SCHEMA §2.17).
    sql: "
CREATE TABLE balance_days (
  household_id     TEXT NOT NULL REFERENCES households(id) ON DELETE CASCADE,
  record_type      TEXT NOT NULL CHECK (record_type IN ('bank_account', 'cash_holding', 'btc_wallet', 'credit_account')),
  record_id        TEXT NOT NULL,
  day              TEXT NOT NULL,
  value            TEXT NOT NULL,
  home_price       TEXT,
  PRIMARY KEY (record_id, day)
);
CREATE INDEX balance_days_household ON balance_days(household_id);

CREATE TABLE btc_price_days (
  day              TEXT PRIMARY KEY,
  usd              TEXT NOT NULL
);
",
}, Migration {
    id: "fiatlife_0005",
    // Bank transactions, the rules that sort them, and what agents sorted (SCHEMA §2.18).
    sql: "
CREATE TABLE bank_transactions (
  id               TEXT PRIMARY KEY,
  household_id     TEXT NOT NULL REFERENCES households(id) ON DELETE CASCADE,
  account_type     TEXT NOT NULL CHECK (account_type IN ('bank_account', 'credit_account')),
  account_id       TEXT NOT NULL,
  external_id      TEXT NOT NULL,
  date             TEXT NOT NULL,
  pending          INTEGER NOT NULL CHECK (pending IN (0, 1)),
  amount           TEXT NOT NULL,
  description      TEXT NOT NULL,
  payee            TEXT NOT NULL,
  memo             TEXT NOT NULL,
  merchant         TEXT NOT NULL,
  category         TEXT,
  splits_json      TEXT,
  source           TEXT CHECK (source IN ('person', 'rule', 'agent', 'match')),
  set_by           TEXT,
  set_utc          TEXT,
  rule_id          TEXT,
  batch_id         TEXT,
  bill_id          TEXT,
  payment_id       TEXT,
  not_a_bill       INTEGER NOT NULL DEFAULT 0 CHECK (not_a_bill IN (0, 1)),
  created_utc      TEXT NOT NULL,
  UNIQUE (account_id, external_id),
  CHECK ((source IS NULL) = (category IS NULL))
);
CREATE INDEX bank_transactions_day ON bank_transactions(household_id, date);

CREATE TABLE transaction_accounts (
  account_id       TEXT PRIMARY KEY,
  household_id     TEXT NOT NULL REFERENCES households(id) ON DELETE CASCADE,
  account_key      TEXT NOT NULL,
  through_utc      TEXT NOT NULL
);

CREATE TABLE merchant_rules (
  id               TEXT PRIMARY KEY,
  household_id     TEXT NOT NULL REFERENCES households(id) ON DELETE CASCADE,
  owner_user_id    TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  merchant         TEXT NOT NULL,
  category         TEXT NOT NULL,
  made_by          TEXT NOT NULL,
  created_utc      TEXT NOT NULL,
  UNIQUE (household_id, owner_user_id, merchant)
);

CREATE TABLE category_batches (
  id               TEXT PRIMARY KEY,
  household_id     TEXT NOT NULL REFERENCES households(id) ON DELETE CASCADE,
  user_id          TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  made_by          TEXT NOT NULL,
  created_utc      TEXT NOT NULL,
  last_utc         TEXT NOT NULL
);
",
}, Migration {
    id: "fiatlife_0006",
    // Payments linked to CypherLog's businesses and projects (SCHEMA §2.19). An empty `ref` is a
    // person's "none", which no rule replaces.
    sql: "
CREATE TABLE transaction_links (
  transaction_id   TEXT NOT NULL REFERENCES bank_transactions(id) ON DELETE CASCADE,
  role             TEXT NOT NULL CHECK (role IN ('business', 'project')),
  ref              TEXT NOT NULL,
  source           TEXT NOT NULL CHECK (source IN ('person', 'rule')),
  set_by           TEXT NOT NULL,
  set_utc          TEXT,
  rule_id          TEXT,
  PRIMARY KEY (transaction_id, role),
  CHECK (source = 'person' OR (role = 'business' AND ref <> '' AND rule_id IS NOT NULL))
);
CREATE INDEX transaction_links_ref ON transaction_links(ref);

CREATE TABLE link_rules (
  id               TEXT PRIMARY KEY,
  household_id     TEXT NOT NULL REFERENCES households(id) ON DELETE CASCADE,
  owner_user_id    TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  merchant         TEXT NOT NULL,
  ref              TEXT NOT NULL,
  shared           INTEGER NOT NULL CHECK (shared IN (0, 1)),
  created_utc      TEXT NOT NULL,
  UNIQUE (household_id, owner_user_id, merchant)
);
",
}, Migration {
    id: "fiatlife_0007",
    // Bitcoin wallets that follow a NoMoXcel wallet (SCHEMA §2.20), with what it last said.
    sql: "
CREATE TABLE wallet_links (
  wallet_id        TEXT PRIMARY KEY REFERENCES btc_wallets(id) ON DELETE CASCADE,
  ref              TEXT NOT NULL,
  shared           INTEGER NOT NULL CHECK (shared IN (0, 1)),
  held_sats        INTEGER NOT NULL CHECK (held_sats >= 0),
  shared_sats      INTEGER NOT NULL CHECK (shared_sats >= 0),
  as_of_utc        TEXT NOT NULL
);
CREATE INDEX wallet_links_ref ON wallet_links(ref);
",
}, Migration {
    id: "fiatlife_0008",
    // The paystub an agent attached to a paycheck that waits for review (SCHEMA §2.21).
    sql: "
CREATE TABLE draft_paystubs (
  draft_id         TEXT PRIMARY KEY REFERENCES drafts(id) ON DELETE CASCADE,
  sha256           TEXT NOT NULL CHECK (length(sha256) = 64),
  name             TEXT NOT NULL
);
CREATE INDEX draft_paystubs_sha ON draft_paystubs(sha256);
",
}, Migration {
    id: "fiatlife_0009",
    // Bills marked paid from their charges (SCHEMA §2.18): what a person's yes taught, and what each
    // charge did to its bill, so it can be undone.
    sql: "
CREATE TABLE bill_merchants (
  bill_id          TEXT NOT NULL REFERENCES bills(id) ON DELETE CASCADE,
  merchant         TEXT NOT NULL,
  household_id     TEXT NOT NULL REFERENCES households(id) ON DELETE CASCADE,
  owner_user_id    TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  auto             INTEGER NOT NULL CHECK (auto IN (0, 1)),
  since            TEXT NOT NULL,
  PRIMARY KEY (bill_id, merchant, owner_user_id)
);
ALTER TABLE bank_transactions ADD COLUMN bill_auto INTEGER NOT NULL DEFAULT 0 CHECK (bill_auto IN (0, 1));
ALTER TABLE bank_transactions ADD COLUMN payment_made INTEGER NOT NULL DEFAULT 0 CHECK (payment_made IN (0, 1));
ALTER TABLE bank_transactions ADD COLUMN paid_before TEXT;
ALTER TABLE bank_transactions ADD COLUMN price_kept INTEGER NOT NULL DEFAULT 0 CHECK (price_kept IN (0, 1));
",
}, Migration {
    id: "fiatlife_0010",
    // What a bill came to each time, from its statements (SCHEMA §2.22).
    sql: concat!(
        "CREATE TABLE bill_statements (", record_columns!(), "
  bill_id       TEXT NOT NULL REFERENCES bills(id) ON DELETE CASCADE,
  due_date      TEXT NOT NULL,
  amount        TEXT NOT NULL,
  period_start  TEXT,
  period_end    TEXT,
  note          TEXT
);
", record_indexes!("bill_statements"), "
CREATE UNIQUE INDEX idx_bill_statements_due ON bill_statements (bill_id, due_date) WHERE deleted_utc IS NULL;
"
    ),
}, Migration {
    id: "fiatlife_0011",
    // Years a person has closed, and their W-2s and tax returns (SCHEMA §2.23).
    sql: "
ALTER TABLE paycheck_settings ADD COLUMN closed_years_json TEXT NOT NULL DEFAULT '[]';

CREATE TABLE tax_years (
  id               TEXT PRIMARY KEY,
  household_id     TEXT NOT NULL REFERENCES households(id) ON DELETE CASCADE,
  user_id          TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  year             INTEGER NOT NULL,
  shared           INTEGER NOT NULL CHECK (shared IN (0, 1)),
  w2s_json         TEXT NOT NULL,
  return_json      TEXT,
  version          INTEGER NOT NULL,
  updated_utc      TEXT NOT NULL,
  UNIQUE (household_id, user_id, year)
);

CREATE TABLE tax_files (
  id               TEXT PRIMARY KEY,
  tax_year_id      TEXT NOT NULL REFERENCES tax_years(id) ON DELETE CASCADE,
  role             TEXT NOT NULL CHECK (role IN ('w2', 'tax_return', 'state_return')),
  sha256           TEXT NOT NULL CHECK (length(sha256) = 64),
  name             TEXT,
  position         INTEGER NOT NULL
);
CREATE INDEX tax_files_sha ON tax_files(sha256);
",
}, Migration {
    id: "fiatlife_0012",
    // The figures taxes are worked out from, by year (SCHEMA §2.24).
    sql: "
CREATE TABLE tax_figures (
  household_id        TEXT NOT NULL REFERENCES households(id) ON DELETE CASCADE,
  year                INTEGER NOT NULL,
  figures_json        TEXT NOT NULL,
  sources_json        TEXT NOT NULL,
  version             INTEGER NOT NULL,
  updated_by_user_id  TEXT REFERENCES users(id) ON DELETE SET NULL,
  updated_utc         TEXT NOT NULL,
  PRIMARY KEY (household_id, year)
);

CREATE TABLE tax_figure_drafts (
  id                  TEXT PRIMARY KEY,
  household_id        TEXT NOT NULL REFERENCES households(id) ON DELETE CASCADE,
  year                INTEGER NOT NULL,
  user_id             TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  token_id            TEXT,
  figures_json        TEXT NOT NULL,
  sources_json        TEXT NOT NULL,
  message             TEXT,
  updated_utc         TEXT NOT NULL
);
CREATE INDEX tax_figure_drafts_household ON tax_figure_drafts(household_id);
",
}, Migration {
    id: "fiatlife_0013",
    // A bonus paid apart from the regular paychecks (SCHEMA §2.12).
    sql: "
ALTER TABLE paychecks ADD COLUMN bonus INTEGER NOT NULL DEFAULT 0 CHECK (bonus IN (0, 1));
",
}, Migration {
    id: "fiatlife_0014",
    // Where a paycheck was deposited (SCHEMA §2.12).
    sql: "
ALTER TABLE paychecks ADD COLUMN deposits_json TEXT NOT NULL DEFAULT '[]';
",
}];
