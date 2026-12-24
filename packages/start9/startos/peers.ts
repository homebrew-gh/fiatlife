import { T } from '@start9labs/start-sdk'
import { peerUrl } from './peerUrl'
import { sdk } from './sdk'

/**
 * Another app's address inside this box, for the links between the two. It isn't a declared
 * dependency: FiatLife works without it. The value is only the address, so the server restarts
 * when that app is installed or removed, not when anything else about it changes.
 */
const urlOf = (packageId: string) => (effects: T.Effects) =>
  sdk.serviceInterface
    .get(effects, { id: 'ui', packageId }, (i) =>
      peerUrl(
        packageId,
        3000,
        i?.addressInfo
          ? i.addressInfo.filter({ kind: 'bridge', predicate: (h) => !h.ssl }).format()
          : null,
      ),
    )
    .const()

export const cypherlogUrl = urlOf('cypherlog')
export const nomoxcelUrl = urlOf('nomoxcel-utxo')
