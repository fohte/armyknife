import { act } from 'react'
import { createRoot, type Root } from 'react-dom/client'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'

import type { Session } from '#types'
import { useAppSessionProjection } from '#use-app-session-projection'

let container: HTMLDivElement
let root: Root | null = null
const projectedByTime = new Map<number, readonly Session[]>()
const setError = () => undefined
const setShowAllInProgress = () => undefined
const setShowAllWaiting = () => undefined
const elapsedStartedAtForSession = () => null
const workTypeNavLabels = {}

beforeEach(() => {
  vi.stubGlobal('IS_REACT_ACT_ENVIRONMENT', true)
})

function makeSession(
  id: string,
  category: Session['category'],
  elapsedSeconds: number,
): Session {
  return {
    id,
    category,
    ...(category === 'later'
      ? {
          categoryWhenNotLater: 'in_progress',
          laterUntil: '2030-01-01T00:01:00Z',
        }
      : {}),
    isPaused: false,
    kind: null,
    title: id,
    preview: null,
    elapsedSeconds,
    unread: false,
    task: null,
    repo: 'sample/repository',
    project: 'sample project',
    parent: null,
    ancestorSessionIds: [],
    pullRequest: null,
  }
}

const expiredSession = makeSession('session-later', 'later', 12)
const unchangedSession = makeSession('session-unchanged', 'needs_action', 24)
const optimisticSessions = [expiredSession, unchangedSession]

function ProjectionProbe({ nowMs }: { nowMs: number }) {
  const projection = useAppSessionProjection({
    optimisticSessions,
    elapsedStartedAtForSession,
    nowMs,
    inboxFilterQuery: '',
    laterExpanded: true,
    selectedId: null,
    setShowAllInProgress,
    setShowAllWaiting,
    workTypeNavLabels,
    view: 'board',
    setError,
  })
  projectedByTime.set(nowMs, projection.sessionsWithElapsedTime)
  return <output>{projection.sessionsWithElapsedTime.length}</output>
}

afterEach(() => {
  if (root !== null) {
    act(() => root?.unmount())
    root = null
  }
  container.remove()
  projectedByTime.clear()
  vi.unstubAllGlobals()
})

it('reuses projected session objects while an expired session stays unchanged', () => {
  container = document.createElement('div')
  document.body.append(container)
  root = createRoot(container)

  act(() => {
    root?.render(<ProjectionProbe nowMs={Date.parse('2030-01-01T00:00:30Z')} />)
  })
  act(() => {
    root?.render(<ProjectionProbe nowMs={Date.parse('2030-01-01T00:01:30Z')} />)
  })
  act(() => {
    root?.render(<ProjectionProbe nowMs={Date.parse('2030-01-01T00:02:30Z')} />)
  })

  const beforeExpiry = projectedByTime.get(Date.parse('2030-01-01T00:00:30Z'))
  const firstExpired = projectedByTime.get(Date.parse('2030-01-01T00:01:30Z'))
  const laterExpired = projectedByTime.get(Date.parse('2030-01-01T00:02:30Z'))
  const identity = () => [
    beforeExpiry?.[0] === expiredSession,
    firstExpired?.[0] === laterExpired?.[0],
    firstExpired?.[1] === unchangedSession,
    laterExpired?.[1] === unchangedSession,
  ]
  expect(identity()).toEqual([true, true, true, true])
})
