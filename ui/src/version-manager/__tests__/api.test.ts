import assert from 'node:assert/strict'
import { describe, it } from 'node:test'

import {
  compareVersions,
  filterLatestPatchPerBranch,
  findPatchUpdates,
  parseDiagnostic,
  pickAutoAliasName,
  suggestAliasName,
  validateAliasName,
} from '../api.ts'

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

  it('keeps only latest patch per release line (major for node, major.minor for php/python)', () => {
    assert.deepEqual(
      filterLatestPatchPerBranch('php', ['8.3.10', '8.3.14', '8.4.1', '8.4.3', '8.2.20']),
      ['8.4.3', '8.3.14', '8.2.20'],
    )
    assert.deepEqual(
      filterLatestPatchPerBranch('python', ['3.12.1', '3.12.7', '3.13.0', '3.11.9', '3.11.10']),
      ['3.13.0', '3.12.7', '3.11.10'],
    )
    assert.deepEqual(
      filterLatestPatchPerBranch('node', ['20.11.0', '20.18.1', '22.9.0', '22.11.0', '18.20.4']),
      ['22.11.0', '20.18.1', '18.20.4'],
    )
  })

  it('finds newer patch updates per installed release line', () => {
    assert.deepEqual(
      findPatchUpdates('php', ['8.3.35', '8.4.26'], ['8.3.36', '8.3.34', '8.4.26', '8.5.0']),
      { '8.3.35': '8.3.36' },
    )
    assert.deepEqual(
      findPatchUpdates('node', ['20.11.0', '22.11.0'], ['20.18.1', '22.11.0', '23.0.0']),
      { '20.11.0': '20.18.1' },
    )
  })

  it('sorts versions numerically including revision suffixes', () => {
    const sorted = ['8.1.34', '8.5.12', '8.5.12-1', '8.5.13', '8.6.0', '8.4.28'].sort((a, b) =>
      compareVersions(b, a),
    )
    assert.deepEqual(sorted, ['8.6.0', '8.5.13', '8.5.12-1', '8.5.12', '8.4.28', '8.1.34'])
  })

  it('picks unique auto-alias names when multiple patches share a branch', () => {
    const taken = new Set<string>(['php86'])
    assert.equal(pickAutoAliasName('php', '8.5.13', taken), 'php85')
    assert.equal(pickAutoAliasName('php', '8.5.12-1', taken), 'php8512')
    assert.equal(pickAutoAliasName('php', '8.5.12', taken), 'php85_2')
    assert.equal(pickAutoAliasName('node', '24.24.0', taken), 'node24')
    assert.equal(pickAutoAliasName('python', '3.15.1', taken), 'py315')
  })
})
