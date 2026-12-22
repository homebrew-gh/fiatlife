import { T } from '@start9labs/start-sdk'
import { peerUrl } from './peerUrl'
import { sdk } from './sdk'

const packageId = 'cypherlog'

/**
 * CypherLog's address inside this box, for the links between the two apps. It isn't a declared
 * dependency: each looks for the other, and both work without it. The value is only the address, so
 * the server restarts when CypherLog is installed or removed, not when anything else about it changes.
 */
export const cypherlogUrl = (effects: T.Effects) =>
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
