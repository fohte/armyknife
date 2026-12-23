import { afterEach, expect, it, vi } from 'vitest'

import { createReferencedSessionStore } from '#referenced-sessions'
import type { PullRequest, Session } from '#types'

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

const flushAnswers = () => new Promise((resolve) => setTimeout(resolve))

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

const pullRequest: PullRequest = {
  number: 64,
  state: 'Open',
  owner: 'sample-org',
  repo: 'example-service',
  title: 'Rotate the bucket',
  url: 'https://github.com/sample-org/example-service/pull/64',
  headSha: 'sample-head-sha',
  ciState: 'Successful',
  isCurrentBranch: true,
}

const shownSession: Session = {
  ...completedSession,
  tasks: completedSession.task === null ? [] : [completedSession.task],
  pullRequest,
  pullRequests: [pullRequest],
}

const renamedTitle = 'Rotate the audit log bucket'
const renamedSession: Session = {
  ...recordedSession,
  title: renamedTitle,
  tasks: [],
  pullRequests: [],
}

const keptEntry = {
  status: 'found',
  value: {
    ...shownSession,
    title: renamedTitle,
    isUnlisted: true,
    hasSessionTree: false,
  },
}

it.each([
  {
    outcome: 'replaces them with the second answer',
    second: answer(renamedSession),
    settled: {
      status: 'found',
      value: { ...renamedSession, isUnlisted: true, hasSessionTree: false },
    },
  },
  {
    outcome: 'keeps them when the second answer fails',
    second: () => Promise.reject(new TypeError('offline')),
    settled: keptEntry,
  },
])(
  'keeps the shown tasks and pull requests while a refresh waits, then $outcome',
  async ({ second, settled }) => {
    let release: () => void = () => undefined
    const held = new Promise<void>((resolve) => {
      release = resolve
    })
    const requests = stubReferences(
      answer(shownSession),
      answer(shownSession),
      answer(renamedSession),
      () => held.then(second),
    )
    const store = createReferencedSessionStore()
    await store.load(closedId)

    store.refresh([closedId])
    // The fourth request follows the first answer of the refresh.
    await vi.waitFor(() => {
      expect(requests().length).toEqual(4)
    })
    const waiting = store.get(closedId)
    release()
    // A failed answer changes nothing to wait for.
    await flushAnswers()

    const getActual = () => ({ waiting, settled: store.get(closedId) })
    await vi.waitFor(() => {
      expect(getActual()).toEqual({ waiting: keptEntry, settled })
    })
  },
)
