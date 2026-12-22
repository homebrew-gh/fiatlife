# FiatLife export format (version 1)

**Export everything** (web app → Settings) downloads one zip holding all of a user's FiatLife data
from the relay-based app. FiatLife's rebuilt server imports this file instead of reading relays, so
the rebuilt server never needs the user's nsec. This document is the contract between the two:
the exporter that wrote it (`apps/web/server/src/export.rs`) was removed in December 2026 and is in the Git history.

The export is read-only. It sends relays only `REQ`, `CLOSE` and NIP-42 `AUTH`, and sends Blossom
only `GET`. It publishes nothing and deletes nothing.

## Privacy

- `records.json` is the user's financial data in plain text. The server builds the zip in memory
  and returns it only as the response to `POST /api/export`, which needs an unlocked session. It
  is never written to the server's data folder, and the server logs only counts.
- Secrets (the SimpleFIN access URL) are replaced by `"[REDACTED]"` unless the user ticks
  **Include the SimpleFIN access URL**. Either way, `manifest.json` lists which records hold
  secrets. Secret values never appear in `manifest.json`.
- `raw.jsonl` holds only what relays already hold: NIP-44 ciphertext, tags and signatures.

## Zip layout

| Path | What |
|------|------|
| `raw.jsonl` | Every in-scope event from every relay, every version, as received |
| `records.json` | The latest version of each record, decrypted, grouped by type |
| `files/<sha256>` | Every Blossom blob a record references, hash checked |
| `manifest.json` | What was read, what is in the zip and what is missing |

The zip is uncompressed (method STORE), with UTF-8 names and no ZIP64, so it holds at most 65,535
files and 4 GiB. A larger export fails with an error instead of producing a truncated zip. The
file name is `fiatlife-export-YYYYMMDDTHHMMSSZ.zip` (UTC). Entries appear in this order:
`raw.jsonl`, `records.json`, `files/…` (sorted), `manifest.json`.

## What is in scope

Only events signed by the user's key whose id and signature verify:

| Kind | Which |
|------|-------|
| 30078 | `d` tag starts with `fiatlife/`, or `subscription:` (CypherLog subscriptions written by older FiatLife builds) |
| 37004 | All of them: CypherLog subscriptions, which FiatLife shows as bills |
| 5 | NIP-09 deletions with an `a` tag naming an in-scope address (`30078:<pubkey>:fiatlife/…`, `30078:<pubkey>:subscription:…`, `37004:<pubkey>:…`), or an `e` tag naming an in-scope event id |

Other kind-30078 events by the same key (other apps' data) are counted as `events_out_of_scope`
in the manifest and are not exported. Events a relay returns that are not the user's, fail
verification, or are not the kind that was asked for are listed under the relay's `rejected` and
are not exported.

## How relays are read

Every configured relay is read in turn over a raw WebSocket, so the exact bytes of each event are
kept. For each kind (30078, 37004, 5) the server pages with `until`, newest first, with `limit`
500, and keeps paging until a page brings no new event. It does not stop on a short page, because
a relay's own cap may be below 500 (see `docs/RELAY_SYNC_RELIABILITY.md`). A relay counts as
**incomplete** (`complete: false`, with reasons in `errors`) when:

- it cannot be reached, or the connection drops;
- a page gets no `EOSE` within 60 seconds;
- it closes a subscription (`CLOSED`), unless the reason is `auth-required` and a retry after
  NIP-42 auth succeeds;
- a full page shares a single `created_at`, so events past the relay's cap at that second may be
  out of reach of `until` paging;
- 2,000 pages go by without the read finishing.

Whatever an incomplete relay did return is still exported. The export fails outright, with no
zip, only when every relay fails without returning a single event.

## `raw.jsonl`

One event per line, UTF-8, each line ending in `\n`. Each line is the event object exactly as the
relay sent it inside `["EVENT", <sub>, <event>]`, byte for byte. Events are deduplicated by id
across relays (the first copy received is kept) and sorted by kind, then `d` tag, then
`created_at`, then id. Every version found on any relay is kept. NIP-01 relays normally hold
only the newest version per address, but different relays may hold different versions.

A literal CR or LF in an event can only be whitespace between JSON tokens, because JSON strings
escape them. If a relay sends one, it is replaced by a space so each event stays on one line, and
the event id is listed in `manifest.json` under `raw_whitespace_normalized`. Signatures cover the
canonical serialization, not these bytes, so every line can still be verified.

## `records.json`

```json
{
  "format": 1,
  "exported_at": "2026-12-20T14:30:10Z",
  "pubkey": "<hex>",
  "secrets_included": false,
  "types": {
    "bill": [ <record>, … ],
    "goal": [ … ],
    …
  },
  "deletions": [ <deletion>, … ],
  "failures": [ <failure>, … ]
}
```

### Types

A record is one address: (kind, `d` tag). Its type comes from the address:

| Address | Type |
|---------|------|
| `fiatlife/<type>/<id>` | `<type>`, e.g. `bill`, `biller`, `btc`, `cash`, `credit`, `goal`, `cypherlog_deleted` |
| `fiatlife/salary`, `fiatlife/budget` | `salary`, `budget` |
| `fiatlife/settings/<name>[/<id>]` | `settings/<name>`, e.g. `settings/app`, `settings/bank`, `settings/simplefin` |
| kind 30078 `subscription:<id>` | `subscription_legacy` |
| kind 37004 | `cypherlog_subscription` |

Any other `fiatlife/` prefix becomes a type of its own under the same rule, so a record type this
document doesn't name is still exported. Records in each type are sorted by `d` tag.

### Record

```json
{
  "d_tag": "fiatlife/bill/0195…",
  "kind": 30078,
  "event_id": "<hex>",
  "created_at": 1797777010,
  "status": "live",
  "data": { … },
  "plaintext": null,
  "error": null,
  "tags": [["d", "fiatlife/bill/0195…"]],
  "versions": 2,
  "deleted_by": [],
  "secret_fields": [],
  "redacted": false
}
```

- **Latest version:** the event with the greatest `created_at`. On a tie, the lowest event id
  wins, as in NIP-01. `event_id`, `created_at`, `tags` and `data` describe that version.
  `versions` is how many versions of the address are in `raw.jsonl`.
- **`data`:** the decrypted JSON payload, embedded **verbatim**: the same key order, number
  spelling and unknown fields at every depth as the plaintext the app wrote. It is re-serialized
  only when secrets are redacted (`redacted: true`), and then only the secret values change.
  `data` is `null` when the record failed, or when a CypherLog subscription is tag-only (empty
  content; its fields are in `tags`).
- **`status`:**
  - `live`: decrypted and parsed, and not a tombstone.
  - `tombstoned`: the payload is an object with `"deleted": true` (how both apps delete). The
    record is kept, not dropped. For type `cypherlog_deleted`, whose records are themselves
    deletion markers for CypherLog subscriptions, `tombstoned` is the normal state.
  - `failed`: the latest version could not be read. `error` is `{"stage", "reason"}`, where
    `stage` is `decrypt` (NIP-44 failed), `parse` (decrypted, but not JSON) or `empty` (a
    `fiatlife/` event with empty content). For `parse`, the decrypted text is in `plaintext`.
- **Content rules:** `fiatlife/` events are always NIP-44 decrypted to self. Kind 37004 and
  `subscription:` content may be empty (tag-only, which is not a failure), plain JSON (used
  as-is), or NIP-44 ciphertext (decrypted).
- **`deleted_by`:** the ids of kind-5 events that cover the latest version. An `a` tag covers it
  when the deletion's `created_at` is at or after the version's, per NIP-09. An `e` tag covers
  it when it names the latest event id. `status` still follows the content, so a record can be
  `live` with a non-empty `deleted_by`. The importer decides what that means.
- **`secret_fields`:** JSON pointers (RFC 6901) into `data` for values that are secrets: in
  `settings/simplefin`, `/accessUrl`, and anywhere, any string that is a URL with a password
  (`scheme://user:password@…`). When `redacted` is true, those values are `"[REDACTED]"`.

### Deletion

Every exported kind-5 event, including those whose target no longer exists on any relay:

```json
{ "event_id": "<hex>", "created_at": 1797777010, "targets": { "a": ["30078:<pubkey>:fiatlife/bill/…"], "e": [] } }
```

### Failure

Every event version that failed to read, the latest version and older ones alike:

```json
{ "event_id": "<hex>", "kind": 30078, "d_tag": "fiatlife/bill/…", "created_at": 1797777010,
  "latest": true, "stage": "decrypt", "reason": "nip44 decrypt: …" }
```

The raw event is always in `raw.jsonl`, so nothing that failed is lost.

### What `records.json` does not do

It does not reproduce merges the apps do when they read. The importer should:

- **Salary:** the apps fold every version of `fiatlife/salary`, keeping `paycheckLog`,
  `payRateHistory` and `id` from an older copy when the newest copy has them empty (see
  `apps/web/server/src/salary_merge.rs` and `mergeSalaryConfigPreserveLogs`). `records.json`
  holds the newest copy as-is, and `raw.jsonl` holds every copy, so redo the fold from there.
- **CypherLog subscriptions:** the apps hide a subscription that a `fiatlife/cypherlog_deleted/…`
  record marks deleted, and dedupe kind 37004 against legacy `subscription:` records. Both sources
  are exported unchanged.

## Blobs: `files/<sha256>`

A record references a blob when a string of 64 hex characters sits under a key whose name
contains `hash` or `sha256` (case-insensitive), at any depth, including in arrays. Today that
means `attachmentHashes[]`, `statementEntries[].hash` and `paycheckLog[].attachmentHash`.
References are collected from every decrypted version, not only the latest, and hashes are
lowercased.

Each referenced blob is fetched from the Blossom server set in `fiatlife/settings/app`
(`blossomUrl`) with `GET <blossomUrl>/<sha256>` and a Blossom `get` authorization (kind 24242). It is written
as `files/<sha256>` only when the SHA-256 of the bytes matches. A blob that can't be fetched, or
that fails the hash check, is listed in the manifest under `blobs.missing`. The bytes are stored
as-is; the content type is not kept.

## `manifest.json`

```json
{
  "format": 1,
  "exported_at": "2026-12-20T14:30:10Z",
  "app": { "name": "fiatlife", "server_version": "0.1.0", "package_version": "0.4.0:19" },
  "pubkey": "<hex>",
  "npub": "npub1…",
  "complete": false,
  "problems": ["relay wss://…: kind 30078: page 3 got no EOSE within 60s (…)"],
  "relays": [
    {
      "url": "wss://… (as configured)",
      "resolved_url": "ws://… (as dialled; StartOS rewrites some hosts)",
      "complete": true,
      "errors": [],
      "events_received": { "30078": 812, "37004": 12, "5": 40 },
      "events_exported": 790,
      "events_out_of_scope": 74,
      "rejected": [{ "event_id": "<hex or null>", "reason": "…" }]
    }
  ],
  "counts": {
    "by_type": {
      "bill": { "records": 40, "live": 35, "tombstoned": 4, "failed": 1, "deleted_by_kind5": 4, "versions": 52 }
    },
    "records": 120,
    "raw_events": 830,
    "deletion_events": 40,
    "failures": 2
  },
  "failures": [ <failure>, … ],
  "blobs": {
    "blossom_url": "https://…",
    "referenced": 18,
    "exported": 17,
    "missing": [{ "sha256": "…", "reason": "https://… answered HTTP 404 Not Found",
                  "referenced_by": [{ "d_tag": "…", "event_id": "…", "latest": true, "path": "/statementEntries/0/hash" }] }]
  },
  "secrets": {
    "included": false,
    "records": [{ "d_tag": "fiatlife/settings/simplefin", "event_id": "…", "fields": ["/accessUrl"], "included": false }]
  },
  "raw_whitespace_normalized": []
}
```

- `events_received` counts unique events per kind from that relay, before scoping. Each relay's
  `events_exported` counts its own events, so with several relays the sum exceeds
  `counts.raw_events`.
- `counts.by_type` always equals what `records.json` holds: for each type, `records` is the
  number of records, `live`, `tombstoned` and `failed` count their `status`, and
  `deleted_by_kind5` counts records with a non-empty `deleted_by`.
- `complete` is true only when every relay was read completely, every latest version was read,
  and no blob is missing. `problems` says why it is false. Failures of older versions only are
  listed in `failures`, but do not make the export incomplete.
- `package_version` comes from the `FL_PACKAGE_VERSION` environment variable, and is `null` when
  that is unset.
- The manifest holds counts, ids, `d` tags, URLs and error messages. It never holds record
  contents or secret values.

## Checking an export

1. `manifest.json` → `complete` is `true`, or every item in `problems` is understood.
2. For each type, `live` in `counts.by_type` matches what the app shows. Bills in the app also
   include CypherLog subscriptions (types `cypherlog_subscription` and `subscription_legacy`,
   minus those `cypherlog_deleted` marks deleted). The paycheck is one `salary` record.
3. `blobs.exported` equals `blobs.referenced`, or each `missing` blob is accounted for.
4. Optional: verify every line of `raw.jsonl` (id and signature) with any Nostr library.
