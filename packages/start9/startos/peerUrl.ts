/**
 * Where to reach the other app from this one's container, or null when it isn't installed.
 * `null` addresses: no web UI. The bridge address is the one StartOS keeps for service-to-service
 * use, and its port is only known by asking; a box that doesn't list one still has the package's name.
 */
export const peerUrl = (packageId: string, port: number, bridge: string[] | null): string | null =>
  bridge
    ? (bridge.find((u) => u.startsWith('http://'))?.replace(/\/+$/, '') ?? `http://${packageId}.startos:${port}`)
    : null
