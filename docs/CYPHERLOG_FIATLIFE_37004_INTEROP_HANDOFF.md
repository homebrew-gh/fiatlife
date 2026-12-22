# CypherLog ↔ FiatLife Interop Handoff (Kind 37004)

> **History.** This describes the relay versions, up to 0.4 (web) and 1.x (Android). Nothing in the current apps works this way.

This document is intended for the CypherLog project team/AI to resolve interoperability issues between CypherLog subscriptions and FiatLife bill UI.

## Problem Summary

FiatLife successfully receives kind `37004` events, but cannot render subscription details because incoming events currently contain only minimal tags and encrypted content that FiatLife cannot decrypt.

Observed cached events in FiatLife:

- `tagsJson` contains only:
  - `["d", "<uuid>"]`
  - `["alt", "Encrypted Cypher Log subscription data"]`
  - `["client", "Cypher Log", "..."]`
- `contentDecryptedJson` is `null` (decryption failed)

Result: FiatLife has no `name`, `cost`, `billing_frequency`, or `subscription_type` to display.

## Relay type and encryption (possible root cause)

**CypherLog does not encrypt events on personal/private relays.** That may be causing the interop issues:

- If the user’s relay is treated as “personal/private” by CypherLog, subscription events may be published with **plaintext** (or empty) content and possibly only minimal tags.
- FiatLife currently assumes content may be NIP-44 encrypted and tries to decrypt; when decryption fails, it falls back to tags. If CypherLog omits canonical tags when it “doesn’t encrypt,” FiatLife has nothing to show.
- Conversely, on a relay CypherLog treats as “public,” events may be encrypted. Then FiatLife must decrypt with the same identity; key/recipient mismatch would also yield “Could not decrypt” and empty UI.

**Recommendation for CypherLog:** Document when encryption is applied (e.g. “encrypt on public relays only; plaintext on private”). For interop, either (a) always emit canonical tags regardless of encryption, or (b) ensure FiatLife’s identity can decrypt when encryption is used. That way “no encrypt on private relay” either gives FiatLife plaintext tags to parse or consistent encrypted content on public relays.

**FiatLife behavior:** On NIP-42 auth’d / whitelisted relays, subscription data in plaintext is accepted. FiatLife treats 37004 content as plaintext JSON when it looks like JSON (e.g. starts with `{` or `[` and parses); otherwise it attempts NIP-44 decryption. So CypherLog can safely publish 37004 with plaintext content on private relays without breaking FiatLife.

## Why UI Looks Wrong

FiatLife can display `37004` subscriptions only if at least one is true:

1. canonical subscription fields are present in tags, or
2. encrypted content decrypts to valid JSON.

Current CypherLog events satisfy neither condition in FiatLife.

## Required Interop Contract for Kind 37004

CypherLog should publish addressable kind `37004` events with at least these tags:

- `d` (required)
- `alt` (required)
- `name` (required)
- `subscription_type` (required)
- `cost` (required)
- `billing_frequency` (required)

Optional but recommended:

- `currency`
- `start_date` (recommended recurring anchor date; supports `MM/dd/yyyy` and `yyyy-MM-dd`)
- `due_day` (1-31; helpful for month/year recurrences)
- `initial_purchase_date` (compatibility alias; `yyyy-MM-dd`)
- `company_id` or `company_name`
- `linked_asset_type`, `linked_asset_id`, `linked_asset_name`
- `notes`

### Canonical Example Event

```json
{
  "kind": 37004,
  "content": "",
  "tags": [
    ["d", "d1955978-dc61-4112-b324-8ad0da28dfa5"],
    ["alt", "Subscription: Netflix"],
    ["name", "Netflix"],
    ["subscription_type", "Streaming"],
    ["cost", "15.99"],
    ["currency", "USD"],
    ["start_date", "01/15/2024"],
    ["due_day", "15"],
    ["billing_frequency", "monthly"],
    ["company_name", "Netflix"],
    ["notes", "4K plan"]
  ]
}
```

## CypherLog-Side Action Items

1. **Always include canonical tags**
   - Do not publish only `d/alt/client` for subscriptions.
   - Keep `alt` human readable (`Subscription: <name>`), not generic encrypted text.

2. **If using encrypted content, keep tags usable**
   - Encryption is fine, but tags must still carry non-sensitive display fields needed for cross-client rendering (`name`, `cost`, `billing_frequency`, `subscription_type`).

3. **NIP-44 recipient/key compatibility**
   - Ensure encryption recipient(s) allow the same Nostr identity to decrypt from FiatLife.
   - If DM-style encryption is used, verify appropriate `p` tags and recipient semantics.

4. **Type/format normalization**
   - `cost` as parseable decimal string (e.g. `"15.99"`).
   - `billing_frequency` values: `weekly|monthly|quarterly|semi-annually|annually|one-time`.
   - `subscription_type` examples: `Streaming`, `Software`, `Health/Wellness`, etc.
   - `start_date` may be `MM/dd/yyyy` (CypherLog style) or `yyyy-MM-dd`; be consistent per client.
   - If both `start_date` and `initial_purchase_date` are emitted, they should represent the same date.

5. **Round-trip safety**
   - Unknown/custom tags should remain stable across edits.
   - `d` must remain stable for replaceable updates.

## FiatLife Parser Notes (Already Implemented)

FiatLife currently:

- reads tags case-insensitively,
- maps `subscription_type` to local subscription categories,
- supports numeric and string cost parsing,
- parses recurring anchors from `start_date`, `initial_purchase_date`, `purchase_date`, and `anchor_date`,
- falls back to tags if content parse/decrypt fails,
- publishes `alt`, `name`, `subscription_type`, `cost`, `billing_frequency`, plus recurring date tags (`start_date`, `initial_purchase_date`) on writes.

So remaining blockers are primarily on the event payload/decryption side.

## Interop Acceptance Tests

CypherLog change is complete when all pass:

1. Create subscription in CypherLog.
2. FiatLife syncs and displays:
   - correct `name`
   - correct `cost`
   - correct `frequency`
   - mapped `subscription_type` category
3. FiatLife debug export row shows:
   - tags include canonical fields above, and/or
   - `contentDecryptedJson` contains valid JSON with those fields.
4. Edit in CypherLog and confirm FiatLife updates same `d` record.
5. Delete in FiatLife and confirm CypherLog respects NIP-09 deletion.

## Current Failure Signature (for quick diagnosis)

If you see this pattern again, interop is still broken:

- tags only `d + alt("Encrypted ...") + client`
- missing `name/cost/billing_frequency/subscription_type`
- FiatLife `contentDecryptedJson = null`

---

If needed, attach one raw relay event and the corresponding FiatLife debug export row to validate exact field mapping.
