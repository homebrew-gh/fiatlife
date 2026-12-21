# Import checklist

How Sam moves their data from the relays to FiatLife's own server (milestone M3). Part 1 is practice
on your own computer and changes nothing that matters. Part 2 is the real thing, once the new Start9
package exists (M7).

The relays, the current app and its server stay as they are throughout. The export zip holds your
finances in plain text and your SimpleFIN address: keep it private, and don't send it to anyone.

## Part 1. Practice on this computer

You need the zip from **Export everything**, made with **Include the SimpleFIN access URL** ticked.

1. In a terminal, from the `fiatlife` folder, run this with the path to your zip:

   ```bash
   server/scripts/practice-import.sh PATH-TO-YOUR-ZIP
   ```

   It makes a new folder in your home folder and does a dry run, a real run and a second run there.
   Nothing is sent anywhere, and the zip is only read.

2. **Compare the counts** under "Compare these with the current app" with what the app shows.
   - Bills include subscriptions that come from CypherLog.
   - Bill payments, pay changes and paychecks are the entries in those histories.

3. **Read "Needs a look"**, if it lists anything:

   | List | What it means | What to do |
   |---|---|---|
   | `refused` | The record was not imported | Decide whether you need it. Stop here if you do |
   | `live_but_deleted_by_kind5` | The app still shows it, although a delete was once sent. Imported | Delete it later if you don't want it |
   | `dangling_refs` | It points at something no longer there. The old link is kept as a note | Usually nothing |
   | `rounded_money` | An amount wasn't a whole number of cents. The exact number is kept as a note | Check the amount looks right |
   | `non_midnight_dates` | A date also had a time. The date is used and the time kept as a note | Usually nothing |
   | `duplicate_company_names` | Two companies share a name. Both are kept | Nothing, or tidy up later |
   | `unnamed`, `filled_in` | Something required was empty, so a stand-in was used | Fix it later in the app |
   | `blossom_url_dropped` | The old file server's address isn't needed any more | Nothing |
   | `read_from_tags_only` | A CypherLog subscription was read from its public part | Check it looks right |
   | anything else | See SCHEMA §8 | Ask |

4. **Look at the checks.** Each should say `OK`. `LOOK` means stop and ask.

5. **Share what you're happy to share.** The output holds counts, record addresses such as
   `fiatlife/bill/…` and field names. It holds no names, amounts or notes of yours.

6. **Delete the practice folder** with the command printed at the end. It holds your real data.

## Part 2. The real import, on the Start9

Don't start until Part 1 is clean and the new package is ready. M7 fills in the exact screens.

1. Confirm your Nostr key is also held in a signer (Amber or a browser extension). The new
   package never reads the copy the old one kept, and its **Remove Old Key** action deletes it. Run that last.
2. If anything was added or changed since your last export, make a new one and run Part 1 on it.
3. Make a StartOS backup.
4. Install the new package over the old one, and create your account and household.
5. Import the zip as a dry run. The report should match Part 1.
6. Import it for real. The report should match the dry run.
7. Import it once more. Everything should be `already_present`, and nothing added.
8. Look through the app: a few bills, the paycheck, each account's balance, a goal, net worth.
9. Say the import is verified. Until then, nothing old is removed.
10. Keep the zip somewhere safe. It is your copy of what was on the relays.

From then on, use the new web app and the Android app from 2.0.0 on. Older Android apps still talk to the
relays, so nothing entered there reaches the new server.
