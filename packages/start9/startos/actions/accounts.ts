import { utils } from '@start9labs/start-sdk'
import { storeJson } from '../fileModels/store.json'
import { sdk } from '../sdk'
import { dataDir, mounts, timezone, uiAddresses, uiPort } from '../utils'

const { InputSpec, Value } = sdk

/** Run the server CLI in a throwaway container on the package volume (the server must be stopped). */
async function cli(effects: Parameters<typeof uiAddresses>[0], args: string[], input?: string) {
  const chosen = (await storeJson.read((s) => s.publicUrl).once()) ?? ''
  const addresses = (await uiAddresses(effects).once()) ?? []
  const publicUrl = chosen || addresses[0] || `http://localhost:${uiPort}`
  return sdk.SubContainer.withTemp(effects, { imageId: 'main' }, mounts(), 'fiatlife-cli', async (sub) => {
    const r = await sub.exec(
      ['/usr/local/bin/fiatlife-run', ...args],
      { env: { FIATLIFE_DATA: dataDir, FIATLIFE_PUBLIC_URL: publicUrl, FIATLIFE_TIMEZONE: timezone }, input },
      120_000,
    )
    const out = `${r.stdout}`.trim()
    const err = `${r.stderr}`.trim()
    if (r.exitCode !== 0) throw new Error(err || out || `fiatlife ${args[0]} failed`)
    return out
  })
}

const slugOf = (title: string) =>
  title
    .trim()
    .toLowerCase()
    .replace(/[^a-z0-9]+/g, '-')
    .replace(/^-+|-+$/g, '')
    .slice(0, 48) || 'home'

export const createAdmin = sdk.Action.withInput(
  'create-admin',

  async () => ({
    name: 'Create First Account',
    description:
      'Make the first admin account (and its household), so you can sign in without a shell. Works once: after any account exists, invite people from the app instead.',
    warning: null,
    allowedStatuses: 'only-stopped',
    group: 'Access',
    visibility: 'enabled',
  }),

  InputSpec.of({
    username: Value.text({
      name: 'Username',
      description: 'Lowercase letters, digits, "-" or "_".',
      required: true,
      default: null,
      placeholder: 'sam',
      patterns: [{ regex: '^[a-z0-9_-]{1,64}$', description: 'Lowercase letters, digits, "-" or "_"' }],
    }),
    method: Value.select({
      name: 'Sign In With',
      description:
        'Nostr: sign in with your key (browser extension or signer app). To import your export, choose this and enter the npub it was made with. Password: this action makes one and shows it once.',
      default: 'nostr',
      values: { nostr: 'My Nostr key (npub)', password: 'A password' },
    }),
    npub: Value.text({
      name: 'Your npub',
      description: 'Only for "My Nostr key". Your public key, npub1… or hex.',
      required: false,
      default: null,
      placeholder: 'npub1…',
      patterns: [{ regex: '^(npub1[02-9ac-hj-np-z]{58}|[0-9a-f]{64})$', description: 'An npub1… or 64-character hex key' }],
    }),
    household: Value.text({
      name: 'Household Name',
      description: 'Your first household, e.g. "Home" or "The Lake House". You can add more in the app.',
      required: true,
      default: 'Home',
      placeholder: 'Home',
      maxLength: 80,
    }),
  }),

  async () => null,

  async ({ effects, input }) => {
    const args = ['bootstrap', '--username', input.username, '--household', slugOf(input.household), '--title', input.household.trim()]
    let password: string | null = null
    if (input.method === 'nostr') {
      if (!input.npub) throw new Error('Enter your npub, or choose "A password".')
      args.push('--npub', input.npub)
    } else {
      password = utils.getDefaultString({ charset: 'a-k,m-z,A-H,J-N,P-Z,2-9', len: 24 })
      args.push('--password-stdin')
    }
    await cli(effects, args, password ? `${password}\n` : undefined)
    return {
      version: '1',
      title: 'Account created',
      message: password
        ? `Start FiatLife, open the Web UI and sign in as "${input.username}" with this password. It is shown only once; change it in the app.`
        : `Start FiatLife, open the Web UI and sign in with your Nostr key.`,
      result: password
        ? { type: 'single', value: password, masked: true, copyable: true, qr: false }
        : null,
    }
  },
)

export const reclaimAccount = sdk.Action.withInput(
  'reclaim-account',

  async () => ({
    name: 'Reset an Account',
    description:
      'For someone locked out: signs the account out everywhere and makes a one-time link (valid 24 hours) to set a new password.',
    warning: 'Every session and app token of this account stops working.',
    allowedStatuses: 'only-stopped',
    group: 'Access',
    visibility: 'enabled',
  }),

  InputSpec.of({
    username: Value.text({
      name: 'Username',
      description: 'The account to reset.',
      required: true,
      default: null,
      placeholder: 'sam',
    }),
  }),

  async () => null,

  async ({ effects, input }) => {
    const out = await cli(effects, ['reclaim', input.username])
    const link = out.split(/\s+/).find((w) => /^https?:\/\//.test(w)) ?? out
    return {
      version: '1',
      title: 'Reset link',
      message: 'Start FiatLife, then open this link (once, within 24 hours) to set a new password.',
      result: { type: 'single', value: link, masked: true, copyable: true, qr: true },
    }
  },
)
