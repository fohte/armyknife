import { describe, expect, it } from 'vitest'

import { describeSavedWait } from '#components/wait-condition-text'
import type { WaitCandidate } from '#components/wait-palette-types'

const task: WaitCandidate = {
  id: 'task:task-example',
  reference: 'task-example',
  kind: 'task',
  title: 'Water the fictional plants',
  number: 58,
}

const pullRequest: WaitCandidate = {
  id: 'pull-request:example-12',
  reference: 'example-12',
  kind: 'pull-request',
  title: 'Publish an imaginary update',
  number: 12,
}

const issue: WaitCandidate = {
  id: 'issue:example-7',
  reference: 'example-7',
  kind: 'issue',
  title: 'Track an imaginary concern',
  number: 7,
}

const session: WaitCandidate = {
  id: 'session:example-session',
  reference: 'task-example',
  kind: 'session',
  title: 'Draft an imaginary guide',
  sessionDetails: {
    category: 'in_progress',
    kind: 'Working',
    title: 'Draft an imaginary guide',
    preview: null,
    elapsedSeconds: 8,
    task: {
      id: 'task-example',
      number: 58,
      title: 'Water the fictional plants',
      priority: null,
    },
    repo: 'sample-org/paper-boat',
  },
}

describe('describeSavedWait', () => {
  it.each<{ name: string; candidates: WaitCandidate[]; conditions: string }>([
    {
      name: 'a pull request waits for a merge',
      candidates: [pullRequest],
      conditions: 'PR #12 is merged',
    },
    {
      name: 'a pull request waits for an approval',
      candidates: [{ ...pullRequest, condition: 'approved' }],
      conditions: 'PR #12 is approved',
    },
    {
      name: 'an issue waits until it is closed',
      candidates: [issue],
      conditions: 'issue #7 is closed',
    },
    {
      name: 'a tq task waits until it is closed',
      candidates: [task],
      conditions: 'tq-58 is closed',
    },
    {
      name: 'a session waits for its tq task',
      candidates: [session],
      conditions: 'tq-58 is closed',
    },
    {
      name: 'two conditions are joined with and',
      candidates: [pullRequest, task],
      conditions: 'PR #12 is merged and tq-58 is closed',
    },
    {
      name: 'three conditions are listed',
      candidates: [pullRequest, issue, task],
      conditions: 'PR #12 is merged, issue #7 is closed and tq-58 is closed',
    },
    {
      name: 'a session and its task are one condition',
      candidates: [task, session],
      conditions: 'tq-58 is closed',
    },
  ])('$name', ({ candidates, conditions }) => {
    expect(describeSavedWait(candidates, task, 2)).toEqual({
      conditions,
      sessions: 'tq-58 · 2 sessions',
    })
  })

  it.each([
    { name: 'counts one session', count: 1, sessions: 'tq-58 · 1 session' },
    { name: 'omits a count of zero', count: 0, sessions: 'tq-58' },
  ])('$name', ({ count, sessions }) => {
    expect(describeSavedWait([pullRequest], task, count)).toEqual({
      conditions: 'PR #12 is merged',
      sessions,
    })
  })
})
