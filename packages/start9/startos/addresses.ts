/**
 * The addresses a browser can open, each once and in the order given. The server won't start with
 * one that isn't a web address, and StartOS also lists link-local IPv6 ones (`[fe80::1%2]`), which
 * browsers don't accept.
 */
export const usableAddresses = (urls: string[]): string[] =>
  [...new Set(urls.map((u) => u.replace(/\/+$/, '')))].filter(
    (u) => URL.canParse(u) && /^https?:$/.test(new URL(u).protocol),
  )
