import { setupManifest } from '@start9labs/start-sdk'
import { installAlert, long, short, updateAlert } from './i18n'

export const manifest = setupManifest({
  id: 'fiatlife',
  title: 'FiatLife',
  license: 'MIT',
  packageRepo: 'https://github.com/homebrew-gh/fiatlife',
  upstreamRepo: 'https://github.com/homebrew-gh/fiatlife',
  marketingUrl: 'https://github.com/homebrew-gh/fiatlife',
  donationUrl: null,
  description: { short, long },
  volumes: ['main'],
  images: {
    main: {
      source: {
        dockerBuild: {
          dockerfile: 'packages/start9/image/Dockerfile',
          workdir: '../..',
        },
      },
      arch: ['x86_64', 'aarch64'],
    },
  },
  alerts: {
    install: installAlert,
    update: updateAlert,
    uninstall: null,
    restore: null,
    start: null,
    stop: null,
  },
  dependencies: {
    mempool: {
      description:
        'Optional — when installed, FiatLife gets the BTC price from your own Mempool instead of mempool.space.',
      optional: true,
      s9pk: null,
      metadata: {
        title: 'Mempool',
        icon: '../assets/mempool.svg',
      },
    },
    'maple-proxy': {
      description:
        'Optional — planned AI provider for transaction categorization and the financial planner. Not used yet. Prompts leave this server for the Maple enclave and are billed to your Maple account.',
      optional: true,
      s9pk: null,
      metadata: {
        title: 'Maple Proxy',
        icon: '../assets/maple-proxy.svg',
      },
    },
  },
})
