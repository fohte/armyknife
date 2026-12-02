import { act } from 'react'
import { createRoot, type Root } from 'react-dom/client'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'

import type { Session } from '#types'
import { useSessionRefreshRevisions } from '#use-session-refresh-revisions'

type RecordSessionChanges = ReturnType<
  typeof useSessionRefreshRevisions
>['recordSessionChanges']

let container: HTMLDivElement
let root: Root | null = null
let recordSessionChanges: RecordSessionChanges | null = null
let sessionRevisions = new Map<string, number>()

const childSession: Session = {
  id: 'child-session',
  category: 'in_progress',
  isPaused: false,
  kind: null,
  title: 'Sample child session',
  preview: null,
  elapsedSeconds: 0,
  unread: false,
  task: null,
  repo: 'sample/repository',
  project: 'sample project',
  parent: null,
  ancestorSessionIds: ['root-session', 'parent-session'],
  pullRequest: null,
}

function currentSessionRevisions() {
  return {
    childRevision: sessionRevisions.get('child-session'),
    parentRevision: sessionRevisions.get('parent-session'),
    rootRevision: sessionRevisions.get('root-session'),
  }
}

function SessionRefreshRevisionsHarness() {
  const state = useSessionRefreshRevisions()
  recordSessionChanges = state.recordSessionChanges
  sessionRevisions = state.sessionRevisions
  return null
}

beforeEach(() => {
  vi.stubGlobal('IS_REACT_ACT_ENVIRONMENT', true)
  container = document.createElement('div')
  document.body.append(container)
  root = createRoot(container)
  act(() => {
    root?.render(<SessionRefreshRevisionsHarness />)
  })
})

afterEach(() => {
  if (root !== null) act(() => root?.unmount())
  root = null
  recordSessionChanges = null
  sessionRevisions = new Map()
  container.remove()
  vi.unstubAllGlobals()
})

it.each([
  {
    operation: 'a proposal is added',
    previous: 'proposal-1',
    next: 'proposal-1-and-2',
  },
  {
    operation: 'a proposal is answered in the child view',
    previous: 'proposal-and-todo',
    next: 'todo-only',
  },
  {
    operation: 'a proposal is withdrawn from the CLI',
    previous: 'proposal-and-todo',
    next: 'todo-only',
  },
  {
    operation: 'a todo is added',
    previous: 'proposal-1',
    next: 'proposal-and-todo',
  },
  {
    operation: 'a todo is completed in the child view',
    previous: 'proposal-and-todo',
    next: 'proposal-only',
  },
  {
    operation: 'a todo is withdrawn from the CLI',
    previous: 'proposal-and-todo',
    next: 'proposal-only',
  },
])('refreshes ancestors when $operation', ({ previous, next }) => {
  act(() => {
    recordSessionChanges?.(
      [childSession.id],
      [{ ...childSession, pendingCardRevision: previous }],
    )
  })
  act(() => {
    recordSessionChanges?.(
      [childSession.id],
      [{ ...childSession, pendingCardRevision: next }],
    )
  })

  expect(currentSessionRevisions()).toEqual({
    childRevision: 2,
    parentRevision: 2,
    rootRevision: 2,
  })
})

it('does not refresh ancestors for preview or status changes when pending cards are unchanged', () => {
  const pendingChildSession = {
    ...childSession,
    pendingCardRevision: 'pending-cards',
  }
  act(() => {
    recordSessionChanges?.([childSession.id], [pendingChildSession])
  })
  act(() => {
    recordSessionChanges?.(
      [childSession.id],
      [
        {
          ...pendingChildSession,
          category: 'waiting',
          isPaused: true,
          activityStatus: 'stopped',
          preview: 'A new child preview',
        },
      ],
    )
  })

  expect(currentSessionRevisions()).toEqual({
    childRevision: 2,
    parentRevision: 1,
    rootRevision: 1,
  })
})

it('refreshes ancestors when a child title changes while a card is pending', () => {
  const pendingChildSession = {
    ...childSession,
    pendingCardRevision: 'pending-cards',
  }
  act(() => {
    recordSessionChanges?.([childSession.id], [pendingChildSession])
  })
  act(() => {
    recordSessionChanges?.(
      [childSession.id],
      [{ ...pendingChildSession, title: 'Updated child session' }],
    )
  })

  expect(currentSessionRevisions()).toEqual({
    childRevision: 2,
    parentRevision: 2,
    rootRevision: 2,
  })
})

it('refreshes ancestors when a child with pending cards leaves the feed', () => {
  act(() => {
    recordSessionChanges?.(
      [childSession.id],
      [
        {
          ...childSession,
          category: 'done',
          isEnded: true,
          pendingCardRevision: 'pending-cards',
        },
      ],
    )
  })
  act(() => {
    recordSessionChanges?.([childSession.id], [])
  })

  expect(currentSessionRevisions()).toEqual({
    childRevision: 2,
    parentRevision: 2,
    rootRevision: 2,
  })
})
