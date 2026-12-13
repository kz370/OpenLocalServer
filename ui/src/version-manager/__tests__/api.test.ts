import assert from 'node:assert/strict'
import { describe, it } from 'node:test'

import { parseDiagnostic, suggestAliasName, validateAliasName } from '../api.ts'

describe('version manager api helpers', () => {
  it('validates alias names identically to core rules', () => {
    assert.equal(validateAliasName('php83'), null)
    assert.equal(validateAliasName('node_22'), null)
    assert.equal(validateAliasName('py-311'), null)
    assert.ok(validateAliasName(''))
    assert.ok(validateAliasName('83php'))
    assert.ok(validateAliasName('php 83'))
    assert.ok(validateAliasName('con'))
    assert.ok(validateAliasName('php'))
    assert.ok(validateAliasName('a'.repeat(33)))
  })

  it('suggests sensible default alias names', () => {
    assert.equal(suggestAliasName('php', '8.3.14'), 'php83')
    assert.equal(suggestAliasName('node', '22.11.0'), 'node22')
    assert.equal(suggestAliasName('python', '3.12.7'), 'py312')
  })

  it('parses structured diagnostics and fallback errors', () => {
    assert.deepEqual(
      parseDiagnostic({ problem: 'Oops', cause: 'Because', fix: 'Retry' }),
      { problem: 'Oops', cause: 'Because', fix: 'Retry' },
    )
    const fallback = parseDiagnostic(new Error('boom'))
    assert.equal(fallback.problem, 'Operation failed.')
    assert.equal(fallback.cause, 'boom')
  })
})
