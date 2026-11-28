import { expect, it } from 'vitest'

import { moveNewSessionRow, stepOptionValue } from '#new-session-rows'

it.each([
  [
    'Claude moves down to Codex',
    { engine: 'claude', row: 'engine' },
    'down',
    { engine: 'codex', row: 'engine' },
  ],
  [
    'Codex moves down to worktree',
    { engine: 'codex', row: 'engine' },
    'down',
    { engine: 'codex', row: 'worktree' },
  ],
  [
    'worktree moves up to Codex',
    { engine: 'claude', row: 'worktree' },
    'up',
    { engine: 'codex', row: 'engine' },
  ],
  [
    'model moves down to effort',
    { engine: 'codex', row: 'model' },
    'down',
    { engine: 'codex', row: 'effort' },
  ],
  [
    'effort stays at the bottom',
    { engine: 'claude', row: 'effort' },
    'down',
    { engine: 'claude', row: 'effort' },
  ],
  [
    'Claude stays at the top',
    { engine: 'claude', row: 'engine' },
    'up',
    { engine: 'claude', row: 'engine' },
  ],
] as const)('%s', (_name, current, direction, expected) => {
  expect(moveNewSessionRow(current, direction)).toEqual(expected)
})

it.each([
  [
    'default advances to the first value',
    ['one', 'two'],
    null,
    'right',
    null,
    'one',
  ],
  [
    'the first value moves back to default',
    ['one', 'two'],
    'one',
    'left',
    null,
    null,
  ],
  [
    'the last value stops at the end',
    ['one', 'two'],
    'two',
    'right',
    null,
    'two',
  ],
  ['default stops at the beginning', ['one', 'two'], null, 'left', null, null],
  [
    'a listed default is not an extra step before the first value',
    ['low', 'medium', 'high'],
    'low',
    'left',
    'medium',
    'low',
  ],
  [
    'a listed default advances directly to the next value',
    ['low', 'medium', 'high'],
    null,
    'right',
    'medium',
    'high',
  ],
  [
    'a listed default moves back to the previous value',
    ['low', 'medium', 'high'],
    null,
    'left',
    'medium',
    'low',
  ],
] as const)(
  '%s',
  (_name, values, current, direction, defaultValue, expected) => {
    expect(stepOptionValue(values, current, direction, defaultValue)).toEqual(
      expected,
    )
  },
)
