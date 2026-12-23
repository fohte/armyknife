import { afterEach, expect, it, vi } from 'vitest'

import { createReferencedSessionStore } from '#referenced-sessions'
import type { Session } from '#types'

const closedId = 'aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa'

const recordedSession: Session = {
  id: closedId,
  category: 'done',
  isEnded: true,
  isClosed: true,
  isPaused: false,
  kind: null,
  title: 'Rotate the delivery log bucket',
  preview: null,
  elapsedSeconds: 0,
  unread: false,
  task: null,
  repo: 'sample-org/example-service',
  project: 'example-service',
  parent: null,
  hasSessionTree: true,
  ancestorSessionIds: [],
  pullRequest: null,
}

const completedSession: Session = {
  ...recordedSession,
  task: { id: 'sample-task', number: 2051, title: 'Rotate logs', priority: 3 },
}

const answer = (session: Session) => () =>
  Promise.resolve(new Response(JSON.stringify({ sessions: [session] })))

function stubReferences(...responses: (() => Promise<Response>)[]) {
  const fetcher = vi.fn<typeof fetch>()
  for (const response of responses) fetcher.mockImplementationOnce(response)
  vi.stubGlobal('fetch', fetcher)
  return () =>
    fetcher.mock.calls.map(([url, init]) => ({ url, body: init?.body }))
}

afterEach(() => {
  vi.unstubAllGlobals()
})

it('shows what is recorded about a session, then what tq and GitHub add', async () => {
  const requests = stubReferences(
    answer(recordedSession),
    answer(completedSession),
  )
  const store = createReferencedSessionStore()

  const loaded = await store.load(closedId.toUpperCase())

  const getActual = () => ({
    loaded,
    entry: store.get(closedId),
    requests: requests(),
  })
  await vi.waitFor(() => {
    expect(getActual()).toEqual({
      loaded: {
        ...recordedSession,
        isUnlisted: true,
        hasSessionTree: false,
      },
      entry: {
        status: 'found',
        value: {
          ...completedSession,
          isUnlisted: true,
          hasSessionTree: false,
        },
      },
      requests: [
        {
          url: '/api/references',
          body: JSON.stringify({ sessions: [closedId] }),
        },
        {
          url: '/api/references',
          body: JSON.stringify({ sessions: [closedId], wait: true }),
        },
      ],
    })
  })
})
