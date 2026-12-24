# FiatLife

Your household's bills, pay, budget, debt, goals, accounts and net worth, kept on your own StartOS
server.

## Trust this server's certificate first

StartOS signs its own `https://` addresses. Each phone and computer has to trust this server's root
certificate once, or FiatLife won't open cleanly at home or over StartTunnel. Steps for every device
are in [Start9's guide](https://docs.start9.com/start-os/trust-ca.html). In short:

1. On the device, open `http://your-server-name.local` (**http**, not https) and download the
   certificate. In StartOS it is also under **System → About this Server**.
2. **Android 13+:** Settings → Security → More security settings → Encryption & credentials → Install a
   certificate → **CA certificate** → Install anyway, and pick the file. Then use Chrome: Firefox needs
   the extra steps in the guide.
3. **iPhone:** download it in Safari, install the profile under Settings → General → VPN & Device
   Management, then turn it on under Settings → General → About → Certificate Trust Settings.

## New here

1. Before starting the service, run **Create First Account**. It shows your password once, so save it.
   Add your **npub** if you also want to sign in with a Nostr key, or add keys later under
   **Settings → Nostr keys**.
2. Start the service, open the **Web UI** and sign in.
3. Add the second person in the app under **Settings → Invite someone**.

## Coming from FiatLife 0.4

1. **Before updating**, open the old app's Settings and use **Export everything**. Tick the SimpleFIN
   box if you want that connection moved. The zip is your finances in plain text: keep it private.
2. Update. Nothing on your relays is deleted.
3. Run **Create First Account** with the **npub** the zip was made with. The import checks this. You sign
   in with the password it shows, so that key doesn't have to be in your browser.
4. Start the service, sign in, and under **Settings → Import** choose the zip. **Check the zip** shows
   what would come in and changes nothing; then import.
5. When everything is there and your Nostr key is safe in a signer app, run **Remove Old Key**.

Use the Android app from version 2.0.0 on. Older ones only talk to relays.

## Addresses

FiatLife works at every address StartOS gives its Web UI: `.local` and the LAN IP at home, StartTunnel
or a domain away from home, Tor (in Tor Browser). Use the `https://` ones: browsers won't keep you
signed in over plain `http://`. You sign in once at each. **Choose Link Address** only picks which
address goes into invitation and password-reset links.

## With CypherLog

With CypherLog on the same server, a payment can be linked to one of its businesses or projects, which then lists it. Each person connects the two once: in both apps, open **Settings**, then **Connected apps**, make a key, and paste it into the other. If either app says it doesn't know where the other is, restart it.

## With NoMoXcel

With NoMoXcel on the same server, a bitcoin wallet here can take its amount from a wallet there. Each person connects their own once: in NoMoXcel, open **Settings**, then **FiatLife**, and make a key. In FiatLife, open **Settings**, then **Connected apps**, and paste it. **Accounts** then lists the NoMoXcel wallets that aren't counted yet. While NoMoXcel is stopped, its wallets keep their last amount.

## Locked out

Stop the service and run **Reset an Account**. It signs that account out everywhere and gives a
one-time link to set a new password. Start the service and open the link within 24 hours.

## Backups

StartOS backups carry everything: the database, attachments and settings. After a restore, every
device reloads its data from the server.
