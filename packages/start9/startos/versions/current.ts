import { IMPOSSIBLE, VersionInfo } from '@start9labs/start-sdk'

/** Latest wrapper revision. Bump `version` in place unless a data migration is required. */
export const current = VersionInfo.of({
  version: '2.2.0:0',
  releaseNotes: {
    en_US:
      '2.2.0: For the Android app, which now shows and sorts bank purchases, counts them in the budget, and opens on what needs a look. Install it from the same release. Nothing changes in the web app or your data. 2.1.0: The web app is laid out for a computer, with a side menu, charts and more on each screen: a six-week forecast for checking, net worth over time, what-if sliders for your pay, and a payoff plan. Purchases now come in through SimpleFIN for linked accounts, and the new Spending screen sorts them into categories by hand, by merchant rule, or with your own AI agent (make its key under Settings; its sorting can be undone). Bills that look paid are pointed out. Bank purchases add to the spent amounts typed into the budget, so clear those for this month. Back up before updating: 2.0 cannot open the data afterwards. 2.0.2: Create First Account always gives you a password, and your npub is optional; Settings can add or remove the Nostr keys that sign you in; the import says when an export was made with a different Nostr key. 2.0.1: Fixes 2.0.0 restarting over and over on boxes that have a link-local IPv6 address. 2.0.0: FiatLife now runs its own server on your StartOS box and keeps your records there, instead of on Nostr relays. Bring your data across with the zip from Export everything: run Create First Account with the same npub, sign in with the password it shows, and import it under Settings. New: a second person can join your household, with combined and separate views; one shared budget with a personal spending line each; bills tagged to a person or partly paid by someone else; password sign-in; bank balances and the BTC price refreshed by the server. It works at every address StartOS gives it. Nothing on your relays is deleted. Use the Android app from 2.0.0 on; older ones still talk to your relays.',
  },
  migrations: {
    // 0.4 kept its data on relays, and its sealed key and settings in state.json. The server starts a
    // new folder beside that file and never reads it; the Remove Old Key action deletes it.
    up: async () => {},
    down: IMPOSSIBLE,
  },
})
