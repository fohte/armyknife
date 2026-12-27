import { expect, it } from 'vitest'

import {
  sessionActionStatusLabel,
  sessionRowStatusLabel,
} from '#session-row-status'
import type { Session } from '#types'

const failedUntilDoneRunningSession: Session = {
  id: 'sample-session',
  category: 'in_progress',
  activityStatus: 'working',
  isPaused: false,
  kind: null,
  title: 'Handle a sample task',
  preview: null,
  elapsedSeconds: 42,
  unread: false,
  task: null,
  repo: 'sample-org/sample-repo',
  project: 'sample-repo',
  parent: null,
  ancestorSessionIds: [],
  pullRequest: null,
  untilDoneNeedsAction: true,
  untilDoneResult: {
    outcome: 'failed',
    taskId: 'sample-task',
    targets: [
      {
        id: 'sample-target',
        kind: 'github_pull_request',
        reference: 'sample-target',
        title: 'Sample target',
        url: null,
        state: 'failed',
      },
    ],
    occurredAt: '2035-01-01T00:00:00Z',
    reason: 'Sample target failed',
  },
}

it.each([
  ['a session waiting on a to-do', 'Todo' as const, 'To-do'],
  ['a stopped session', 'Stopped' as const, 'Stopped'],
])('labels %s for the session list and its aria label', (_, kind, expected) => {
  expect(sessionRowStatusLabel({ category: 'needs_action', kind })).toBe(
    expected,
  )
})

it.each([
  {
    name: 'a running session after a failed Later wait',
    session: failedUntilDoneRunningSession,
    expected: 'Working',
  },
  {
    name: 'a stopped session after a failed Later wait',
    session: {
      ...failedUntilDoneRunningSession,
      category: 'needs_action',
      activityStatus: 'stopped',
      waitingItems: [{ kind: 'Stopped', since: '2035-01-01T00:00:00Z' }],
    } satisfies Session,
    expected: 'Stopped',
  },
])('labels $name from its server category', ({ session, expected }) => {
  expect(sessionRowStatusLabel(session)).toBe(expected)
})

it.each([
  ['a Later session with a to-do kind', 'Todo' as const, 'Later'],
  ['a Later session with an error kind', 'Error' as const, 'Later'],
])('labels %s for action summaries', (_, kind, expected) => {
  expect(sessionActionStatusLabel({ category: 'later', kind })).toBe(expected)
})
