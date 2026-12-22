import assert from 'node:assert/strict'
import { test } from 'node:test'
import { peerUrl } from '../startos/peerUrl.ts'

test('CypherLog is reached at its bridge address, by name without one, and not at all when missing', () => {
  assert.equal(peerUrl('cypherlog', 3000, ['http://10.0.3.1:49160/']), 'http://10.0.3.1:49160')
  assert.equal(peerUrl('cypherlog', 3000, []), 'http://cypherlog.startos:3000')
  assert.equal(peerUrl('cypherlog', 3000, null), null)
})
