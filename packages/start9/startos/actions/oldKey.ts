import { rm, stat } from 'node:fs/promises'
import { sdk } from '../sdk'

const { InputSpec, Value } = sdk

/** What 0.4.0 kept beside where the new server's folder is now: the sealed nsec, relays and settings. */
const OLD = ['state.json', 'cookie.key']

const present = async () => {
  const found: string[] = []
  for (const name of OLD) {
    const path = sdk.volumes.main.subpath(name)
    if (await stat(path).then(() => true, () => false)) found.push(path)
  }
  return found
}

/**
 * The upgrade leaves the old files alone, and the new server never reads them. Removing them is a
 * step of its own, because the sealed key in them may be someone's only copy (SCHEMA §11, Q3).
 */
export const removeOldKey = sdk.Action.withInput(
  'remove-old-key',

  async () => ({
    name: 'Remove Old Key',
    description:
      'Deletes what FiatLife 0.4 left on this server: your Nostr key (locked with your old passphrase) and its relay settings. FiatLife no longer uses them.',
    warning: 'This can’t be undone. Be sure your key is also in a signer app or another backup.',
    allowedStatuses: 'any',
    group: 'Clean Up',
    visibility: 'enabled',
  }),

  InputSpec.of({
    saved: Value.toggle({
      name: 'My key is saved somewhere else',
      description: 'For example in Amber, a browser extension or a written backup.',
      default: false,
    }),
  }),

  async () => null,

  async ({ input }) => {
    if (!input.saved) throw new Error('Nothing was removed. Save your key somewhere else first, then turn the switch on.')
    const found = await present()
    for (const path of found) await rm(path)
    return {
      version: '1',
      title: found.length ? 'Old key removed' : 'Nothing to remove',
      message: found.length
        ? 'It is gone from this server. StartOS backups made before now still hold it.'
        : 'This server has no files from FiatLife 0.4.',
      result: null,
    }
  },
)
