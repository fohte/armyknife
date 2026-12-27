import { expect, it } from 'vitest'

import { sessionRowStatusLabel } from '#session-row-status'

it.each([
  ['a session waiting on a to-do', 'Todo' as const, 'To-do'],
  ['a stopped session', 'Stopped' as const, 'Stopped'],
])('labels %s for the session list and its aria label', (_, kind, expected) => {
  expect(sessionRowStatusLabel({ category: 'needs_action', kind })).toBe(
    expected,
  )
})
