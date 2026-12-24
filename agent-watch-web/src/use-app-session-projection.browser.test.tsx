import { act } from 'react'
import { createRoot, type Root } from 'react-dom/client'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'

import type { Session } from '#types'
import { useAppSessionProjection } from '#use-app-session-projection'

let container: HTMLDivElement
let root: Root | null = null
const projectedByTime = new Map<number, readonly Session[]>()
const setError = () => undefined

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
    nowMs,
    inboxFilterQuery: '',
    laterExpanded: true,
    doneExpanded: false,
    setError,
  })
  projectedByTime.set(nowMs, projection.sessionsWithElapsedTime)
  return <output>{projection.sessionsWithElapsedTime.length}</output>
}

const mergeable: Partial<Session> = {
  pullRequests: [
    {
      number: 12,
      state: 'Open',
      owner: 'sample-org',
      repo: 'service',
      title: 'Limit the retries',
      readyToMergeSince: '2030-01-01T00:00:00Z',
    },
  ],
}

const sessionsWithPullRequests: Session[] = [
  {
    ...makeSession('session-later-wait', 'later', 1),
    laterUntil: null,
    untilDone: { waiting: true, targets: [] },
    ...mergeable,
  },
  { ...makeSession('session-done-pr', 'done', 1), ...mergeable },
  { ...makeSession('session-later-only', 'later', 1), laterUntil: null },
  makeSession('session-done-only', 'done', 1),
]

function FoldedProbe({
  query,
  onProjection,
}: {
  query: string
  onProjection: (projection: ReturnType<typeof useAppSessionProjection>) => void
}) {
  onProjection(
    useAppSessionProjection({
      optimisticSessions: sessionsWithPullRequests,
      nowMs: Date.parse('2030-01-01T00:00:30Z'),
      inboxFilterQuery: query,
      laterExpanded: false,
      doneExpanded: false,
      setError,
    }),
  )
  return null
}

it.each(['', 'kind:merge'])(
  'moves to and closes the pull requests of folded sessions with the query "%s"',
  (query) => {
    container = document.createElement('div')
    document.body.append(container)
    root = createRoot(container)
    let snapshot = {}

    act(() => {
      root?.render(
        <FoldedProbe
          query={query}
          onProjection={(projection) => {
            snapshot = {
              count: projection.inboxItemCount,
              rows: projection.inboxSort.navigationRows.map(
                ({ session }) => session.id,
              ),
              closable: projection.closableSessions.map(({ id }) => id),
            }
          }}
        />,
      )
    })

    expect(snapshot).toEqual({
      count: 2,
      rows: ['session-later-wait', 'session-done-pr'],
      closable:
        query === ''
          ? ['session-later-wait', 'session-done-pr', 'session-done-only']
          : ['session-later-wait', 'session-done-pr'],
    })
  },
)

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
