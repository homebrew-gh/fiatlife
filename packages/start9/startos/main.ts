import { storeJson } from './fileModels/store.json'
import { i18n } from './i18n'
import { mempoolInterfaceId, mempoolInternalUrl, mempoolPackageId } from './mempool'
import { cypherlogUrl, nomoxcelUrl } from './peers'
import { sdk } from './sdk'
import { mounts, timezone, uiAddresses, uiPort } from './utils'

export const main = sdk.setupMain(async ({ effects }) => {
  console.info(i18n('Starting FiatLife'))

  // Reading both with const() restarts the server when either changes.
  const chosen = (await storeJson.read((s) => s.publicUrl).const(effects)) ?? ''
  const addresses = (await uiAddresses(effects).const()) ?? []
  const publicUrl = chosen || addresses[0] || `http://localhost:${uiPort}`
  // The server answers at every address StartOS gives the web UI (LAN, StartTunnel, Tor, …);
  // the chosen one is only what links (invitations, password resets) are built from (P8).
  const also = addresses.filter((a) => a !== publicUrl)
  console.info(`Link address: ${publicUrl}; also answering at: ${also.join(', ') || 'none'}`)

  // Only set when Mempool is installed, so the server doesn't wait on a dead host.
  const mempoolUrls =
    (await sdk.serviceInterface
      .get(
        effects,
        { id: mempoolInterfaceId, packageId: mempoolPackageId },
        (i) => i?.addressInfo?.format() ?? null,
      )
      .const()) ?? null
  const mempool = mempoolUrls
    ? (mempoolUrls.find((u) => u.startsWith('http://') && u.includes('.startos')) ?? mempoolInternalUrl)
    : null

  const cypherlog = await cypherlogUrl(effects)
  const nomoxcel = await nomoxcelUrl(effects)
  // The server refuses private addresses unless they are listed.
  const reach = [mempool, cypherlog, nomoxcel].flatMap((u) => (u ? [new URL(u).hostname] : []))

  const subcontainer = await sdk.SubContainer.of(
    effects,
    { imageId: 'main' },
    mounts(),
    'fiatlife-sub',
  )

  return sdk.Daemons.of(effects).addDaemon('primary', {
    subcontainer,
    exec: {
      command: ['/usr/local/bin/fiatlife-run', 'serve'],
      env: {
        FIATLIFE_PUBLIC_URL: publicUrl,
        FIATLIFE_ALSO_URLS: also.join(','),
        FIATLIFE_TIMEZONE: timezone,
        ...(mempool ? { FIATLIFE_MEMPOOL_URL: mempool } : {}),
        ...(cypherlog ? { FIATLIFE_PEER_CYPHERLOG_URL: cypherlog } : {}),
        ...(nomoxcel ? { FIATLIFE_PEER_NOMOXCEL_URL: nomoxcel } : {}),
        ...(reach.length ? { FIATLIFE_OUTBOUND_ALLOW: reach.join(',') } : {}),
      },
    },
    ready: {
      display: i18n('Web UI'),
      fn: async () => {
        try {
          const res = await fetch(`http://localhost:${uiPort}/api/v1/health`)
          return res.ok
            ? { result: 'success', message: i18n('The FiatLife web UI is ready') }
            : { result: 'failure', message: i18n('The FiatLife web UI is not ready') }
        } catch {
          return { result: 'starting', message: i18n('Starting FiatLife') }
        }
      },
    },
    requires: [],
  })
})
