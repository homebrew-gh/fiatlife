# M6 review: the Android app on FiatLife's own server

For Sam to review and close (see [`MILESTONES.md`](../MILESTONES.md)). Walked on 21 Dec 2026 in an
Android 14 emulator, against a local server holding the generated export (`server/tests/golden/export.zip`)
behind HTTPS with a made-up root certificate, and two made-up people. No real data was used.

## Walked in the emulator

| Area | What was done | Result |
|---|---|---|
| Certificate | Connect without the root certificate: the app says why, with the steps. Install it by those steps, try again | Pass |
| Sign-in | Password (wrong and right); signer link with a stand-in signer and relay (wrong secret and right) | Pass |
| Screens | Home, spending, bills, companies, accounts, net worth, debt planner, paycheck, goals, settings | Pass |
| Combined / Mine / the other person | Home and bills | Pass |
| Bills | Add one that someone else partly pays, tag to a person, edit, pay | Pass |
| No network | Edit a bill, pay a bill, close and reopen the app, reconnect: both are sent | Pass |
| Clash | Two people change the same amount: the app shows both and keeps the one chosen | Pass |
| Files | Attach a PDF to a bill and to a card; open it in another app | Pass |
| PIN lock and reminders | Set a PIN, wrong and right; a reminder seven days before a bill | Pass |
| Sign out | The records and files on the phone are gone | Pass |
| Release build | Installs beside the debug one; signer link, screens and paying a bill | Pass |

## Found and fixed on that walk

- Signer links never worked: the app's own encryption isn't standard NIP-44. They now use the standard one.
- Net worth left out bitcoin with no network. The last price is now kept.
- A statement attached from a bill's own page was dropped without a word, and opening one used a file link that
  Android refuses. Both came from the relay app.
- With a PIN on, picking a file or answering the notification question locked the app and closed the form. The
  app now lets you back in for two minutes after those two.
- The notice about a server that can't be reached was hidden behind the clock on some screens.

## For Sam, on a real phone

1. Install the app and connect to the Start9 at its `.local` address, then at its LAN IP. Follow the
   certificate steps if it asks.
2. Sign in with Amber.
3. Compare Home and net worth with the web app.
4. Turn on airplane mode, edit something, turn it off, and look for the edit in the web app.

## Not checked

- Amber or any other real signer app, a real Start9, a real phone, and Android versions other than 14.
- Sharing records in bulk, joint accounts, logging a paycheck and the budget were not edited in the emulator.

## Choices to confirm

- Decided by Sam, 21 Dec 2026: bill reminders stay on the phone, and the web app has none. Before each check, twice a day,
  the phone asks the server what changed; with no answer it reminds from its own copy.
- Inviting a person, importing, and connecting SimpleFIN are only in the web app.
- Decided by Sam, 21 Dec 2026: a new monthly bill starts at its first due date after it was added, in the server, web and
  Android. Yearly bills with no date had the same fault and got the same fix.
- If someone else signs in on the phone, they replace the first person's records there, and edits not yet
  sent are lost. The sign-in screen says so.
