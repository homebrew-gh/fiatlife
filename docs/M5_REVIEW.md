# M5 review: the web app on FiatLife's own server

For Sam to review and close (see [`MILESTONES.md`](../MILESTONES.md)). Walked on 21 Dec 2026 in a
headless Chromium against a local server holding the generated export (`server/tests/golden/export.zip`)
and three made-up people. No real data was used.

At the time the relay build was the default and this one was `npm run build:server`. It is now the only build, `npm run build`.

## Walked in a browser

| Area | What was done | Result |
|---|---|---|
| Sign-in | Password; browser extension (a stand-in for one); the message when there is none; signing out ends the session | Pass |
| Joining | By link with a password; by Nostr key; a password reset link, which works once | Pass |
| Import | Check the zip (changes nothing), read the report, import | Pass |
| Screens | Home, spending, bills, accounts, paycheck, goals, net worth, settings, as two people | Pass |
| Bills | Add, tag to a person, mark partly paid by someone else, edit, pay; the other person pays a shared bill | Pass |
| One household budget | Two people open it, edit different lines at once, add to the same line at once, type slowly over a save; the figure on Home matches in every view | Pass |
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
- The household has one budget that everyone sees and edits (PROPOSALS F14), with a personal spending
  line for each person. If you both add to the same line, both amounts count. If you both set the same
  target, the last one stays.
- Someone who joins with their own export keeps everything in it except its budget, because the
  household already has one. The import report says so.
