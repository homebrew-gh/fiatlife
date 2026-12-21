import assert from 'node:assert/strict'
import { test } from 'node:test'
import { usableAddresses } from '../startos/addresses.ts'

test('every address a browser can open is kept once, in order', () => {
  const good = [
    'https://money.example.com',
    'https://box.local:49443',
    'https://192.168.1.50:49443',
    'https://[fd00::5]:49443',
    'http://abcdefexample.onion',
  ]
  assert.deepEqual(usableAddresses([...good, 'https://box.local:49443/']), good)
})

test('an address the server would refuse to start with is left out', () => {
  // StartOS lists a link-local IPv6 address with its network card's number.
  assert.deepEqual(
    usableAddresses(['https://box.local:49443', 'https://[fe80::1%2]:49443', 'fiatlife.startos:3000', '']),
    ['https://box.local:49443'],
  )
})
