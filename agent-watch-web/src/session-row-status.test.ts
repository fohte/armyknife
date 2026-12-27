import { expect, it } from 'vitest'

import {
  sessionActionStatusLabel,
  sessionRowStatusLabel,
} from '#session-row-status'

it.each([
  ['a session waiting on a to-do', 'Todo' as const, 'To-do'],
  ['a stopped session', 'Stopped' as const, 'Stopped'],
])('labels %s for the session list and its aria label', (_, kind, expected) => {
  expect(sessionRowStatusLabel({ category: 'needs_action', kind })).toBe(
    expected,
  )
})

it.each([
  ['a Later session with a to-do kind', 'Todo' as const, 'Later'],
  ['a Later session with an error kind', 'Error' as const, 'Later'],
])('labels %s for action summaries', (_, kind, expected) => {
  expect(sessionActionStatusLabel({ category: 'later', kind })).toBe(expected)
})
