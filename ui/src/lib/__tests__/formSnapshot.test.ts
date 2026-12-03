import assert from 'node:assert/strict'
import { test } from 'node:test'

import { sameSnapshot } from '../formSnapshot.ts'

test('an equal value in a new object is already saved, so it is not stored again', () => {
  const saved = { key: 'htaccess:shop.test', value: { content: 'Options -Indexes', exists: true } }
  assert.equal(sameSnapshot(saved, 'htaccess:shop.test', { content: 'Options -Indexes', exists: true }), true)
})

test('a changed value or another form is stored', () => {
  const saved = { key: 'a', value: { content: 'x' } }
  assert.equal(sameSnapshot(saved, 'a', { content: 'x ' }), false)
  assert.equal(sameSnapshot(saved, 'b', { content: 'x' }), false)
})
