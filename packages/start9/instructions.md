# FiatLife

Your household's bills, pay, budget, debt, goals, accounts and net worth, kept on your own StartOS
server.

## Get started

[scrappletown.com/get-started](https://scrappletown.com/get-started/) has the same steps with more detail.

1. Trust this server's certificate on your computer (below).
2. Run **Create First Account** and choose a username. StartOS makes the password. Save both in your
   password manager, in an entry named FiatLife: the password is shown only once. FiatLife doesn't start
   before this is done. Leave the npub empty unless you already use Nostr.
3. Start FiatLife, open the **Web UI** at an address that begins with `https://`, and sign in.
4. Add your first bill.
5. Make a backup: in StartOS, open **System**, then **Backups**, and choose **Create**.
6. Connect your phone (below).
7. To share the household, open **Settings** in the web app and use **Invite someone**.

## Connect your phone

1. Install the FiatLife Android app and trust the certificate on the phone.
2. In StartOS, open FiatLife and choose **Interfaces**.
3. Find the `https://` address marked **Private** under your StartTunnel gateway. If you don't use
   StartTunnel, find the `.local` one, which works only at home.
4. Click **QR** next to it and scan the code in the app. You can also type the address.
5. Sign in with the username and password you saved.

This is a different code from WireGuard's, which StartTunnel shows and the WireGuard app scans.

## Trust this server's certificate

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
