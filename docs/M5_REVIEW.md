# M5 review: the web app on FiatLife's own server

For Sam to review and close (see [`MILESTONES.md`](../MILESTONES.md)). Walked on 21 Dec 2026 in a
headless Chromium against a local server holding the generated export (`server/tests/golden/export.zip`)
and three made-up people. No real data was used.

Today's relay build is still the default (`npm run build`). The new one is `npm run build:server`.

## Walked in a browser

| Area | What was done | Result |
|---|---|---|
| Sign-in | Password; browser extension (a stand-in for one); the message when there is none; signing out ends the session | Pass |
| Joining | By link with a password; by Nostr key; a password reset link, which works once | Pass |
| Import | Check the zip (changes nothing), read the report, import | Pass |
| Screens | Home, spending, bills, accounts, paycheck, goals, net worth, settings, as two people | Pass |
| Bills | Add, tag to a person, mark partly paid by someone else, edit, pay; the other person pays a shared bill | Pass |
| Combined / Mine / the other person | Home, bills, net worth and paycheck | Pass |
| Sharing | Make a kind of record private; mark an account joint; a joint account can't be made private | Pass |
| Money records | Add an account, cash, a bitcoin wallet, a card with its bill; a goal added, updated, deleted; a budget target | Pass |
| Files | Attach a statement to a card | Pass |
| Phone width | Home, bills, net worth, paycheck, settings: nothing sticks out sideways | Pass |

## Checked by the automated tests, not in the browser

- Signing in through a signer link (NIP-46), against a stand-in signer.
- Two people's clashing edits, half-finished saves, a lost answer while paying.
- Due dates and net worth against `docs/vectors/`.

## Not checked

- A real Amber or other signer app, a real browser extension, and the real SimpleFIN.
- Logging a paycheck, opening an attachment and connecting SimpleFIN by hand in the browser.

## Choices to confirm

- Decided by Sam, 21 Dec 2026: an untagged bill is its owner's, on the screens and in the server's breakdown.
- A joint account counts in the combined view only.
- The combined budget (SCHEMA §1.6) isn't built: it isn't in M5's list. Spending shows your own budget.
