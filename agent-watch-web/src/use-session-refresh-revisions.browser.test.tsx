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

it('refreshes ancestors after child proposals are added or resolved', () => {
  const changes = [
    { operation: 'proposal added', preview: 'A child is waiting' },
    {
      operation: 'proposal answered in child view',
      preview: 'The child resumed',
    },
    {
      operation: 'proposal withdrawn from CLI',
      preview: 'The child continued',
    },
  ]
  const revisionsAfterChanges: {
    operation: string
    childRevision: number | undefined
    parentRevision: number | undefined
    rootRevision: number | undefined
  }[] = []

  for (const change of changes) {
    const changedSession = { ...childSession, preview: change.preview }
    act(() => {
      recordSessionChanges?.([changedSession.id], [changedSession])
    })
    revisionsAfterChanges.push({
      operation: change.operation,
      childRevision: sessionRevisions.get('child-session'),
      parentRevision: sessionRevisions.get('parent-session'),
      rootRevision: sessionRevisions.get('root-session'),
    })
  }

  expect(revisionsAfterChanges).toEqual([
    {
      operation: 'proposal added',
      childRevision: 1,
      parentRevision: 1,
      rootRevision: 1,
    },
    {
      operation: 'proposal answered in child view',
      childRevision: 2,
      parentRevision: 2,
      rootRevision: 2,
    },
    {
      operation: 'proposal withdrawn from CLI',
      childRevision: 3,
      parentRevision: 3,
      rootRevision: 3,
    },
  ])

  act(() => {
    recordSessionChanges?.(['child-session'], [])
  })

  const revisionsAfterRemoval = () => ({
    childRevision: sessionRevisions.get('child-session'),
    parentRevision: sessionRevisions.get('parent-session'),
    rootRevision: sessionRevisions.get('root-session'),
  })
  expect(revisionsAfterRemoval()).toEqual({
    childRevision: 4,
    parentRevision: 4,
    rootRevision: 4,
  })
})
