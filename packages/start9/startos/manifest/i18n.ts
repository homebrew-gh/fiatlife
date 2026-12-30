export const short = {
  en_US: 'Your household’s bills, pay, budget, debt and net worth, on a server you own.',
}

export const long = {
  en_US:
    'FiatLife tracks bills, paychecks, a household budget, debt, savings goals, bank accounts, bitcoin and net worth. This package runs the FiatLife server on your StartOS box: your records and files stay here, in one database that StartOS backs up. Invite a second person and see your finances together or apart. Balances can update through SimpleFIN. Sign in with a username and password, or with a Nostr key if you already have one. Part of the homebrew suite beside CypherLog, ERV and NoMoXcel.',
}

export const installAlert = {
  en_US:
    'StartOS asks you to create your account before the first start. Have your password manager ready: the password is shown only once. Trust this server’s root certificate on each phone and computer too, so its https addresses open.',
}

export const updateAlert = {
  en_US:
    'Back up first. If you already use FiatLife 2.0 or later, that is all. Coming from 0.4: this version keeps your records on this server instead of on Nostr relays, and does not read the old ones. Before updating, open Settings in FiatLife and use Export everything, with the SimpleFIN box ticked if you want that connection moved. Keep the zip: you import it after the update. Nothing on your relays is deleted. Anything entered in a 1.x Android app after the export will not appear here: replace it with the app from the same release.',
}
