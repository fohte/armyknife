import { afterEach, expect, it, vi } from 'vitest'

import type { AgentUsage } from '#agent-usage'
import { startSessionFeed } from '#session-feed'
import type { Session, SessionsResponse } from '#types'

afterEach(() => {
  vi.useRealTimers()
  vi.unstubAllGlobals()
  vi.restoreAllMocks()
})

class FakeEventSource {
  private listeners = new Map<string, EventListenerOrEventListenerObject>()
  readyState = 0
  closed = false

  addEventListener(type: string, callback: EventListenerOrEventListenerObject) {
    this.listeners.set(type, callback)
  }

  removeEventListener(type: string, listener: EventListener) {
    if (this.listeners.get(type) === listener) {
      this.listeners.delete(type)
    }
  }

  close() {
    this.closed = true
  }

  emit(type: string, data?: string) {
    if (type === 'open') {
      this.readyState = 1
    }
    const event = new Event(type)
    if (data !== undefined) {
      Object.defineProperty(event, 'data', { value: data })
    }
    const listener = this.listeners.get(type)
    if (typeof listener === 'function') {
      listener(event)
    } else {
      listener?.handleEvent(event)
    }
  }
}

class FakeVisibilityTarget {
  visibilityState: DocumentVisibilityState = 'visible'
  private listeners = new Set<EventListener>()

  addEventListener(_type: 'visibilitychange', listener: EventListener) {
    this.listeners.add(listener)
  }

  removeEventListener(_type: 'visibilitychange', listener: EventListener) {
    this.listeners.delete(listener)
  }

  setVisibility(visibilityState: DocumentVisibilityState) {
    this.visibilityState = visibilityState
    for (const listener of this.listeners) {
      listener(new Event('visibilitychange'))
    }
  }
}

it('forwards review document SSE events to the active panels', () => {
  const source = new FakeEventSource()
  const changes: string[] = []
  const stop = startSessionFeed(
    () => {},
    () => {},
    {
      fetcher: vi.fn<typeof fetch>().mockResolvedValue(
        jsonResponse({
          mode: 'full',
          token: 'fixture-snapshot',
          revision: 1,
          sessions: [],
        }),
      ),
      createEventSource: () => source,
      onReviewDocumentsChange: () => changes.push('changed'),
    },
  )
  source.emit('review-documents', 'changed')
  stop()

  expect(changes).toEqual(['changed'])
})

it('forwards the list of running commands', () => {
  const source = new FakeEventSource()
  const lists: unknown[] = []
  const stop = startSessionFeed(
    () => {},
    () => {},
    {
      fetcher: vi.fn<typeof fetch>().mockResolvedValue(
        jsonResponse({
          mode: 'full',
          token: 'fixture-snapshot',
          revision: 1,
          sessions: [],
        }),
      ),
      createEventSource: () => source,
      onCommandRuns: (runs) => lists.push(runs),
    },
  )
  const running = {
    runId: 'run-1',
    sessionId: 'sample-session',
    sessionTitle: 'Sample session',
    messageText: 'Run `! echo first` now.',
    commands: ['echo first'],
    startedAt: 1_000,
    cancelling: false,
  }
  source.emit('command-runs', JSON.stringify([running]))
  source.emit('command-runs', 'not JSON')
  source.emit('command-runs', JSON.stringify([{ runId: 'run-2' }]))
  source.emit('command-runs', '[]')
  stop()
  source.emit('command-runs', '[]')

  expect(lists).toEqual([[running], []])
})

function deferred<T>() {
  let resolve: (value: T) => void = () => {}
  const promise = new Promise<T>((promiseResolve) => {
    resolve = promiseResolve
  })

  return { promise, resolve }
}

function jsonResponse(body: unknown) {
  const responseBody =
    typeof body === 'object' && body !== null && !('mode' in body)
      ? { mode: 'full', token: 'fixture-token', ...body }
      : body

  return new Response(JSON.stringify(responseBody), {
    status: 200,
    headers: { 'Content-Type': 'application/json' },
  })
}

function session(id: string, title: string, elapsedSeconds: number) {
  return {
    id,
    isPaused: false,
    category: 'in_progress',
    kind: null,
    title,
    preview: null,
    elapsedSeconds,
    unread: false,
    task: null,
    repo: 'example/service',
    pullRequest: null,
  }
}

it('requests deltas and restores the ordered full session response', async () => {
  const source = new FakeEventSource()
  const firstReceived = deferred<undefined>()
  const secondReceived = deferred<undefined>()
  const thirdReceived = deferred<undefined>()
  const responses: {
    response: SessionsResponse
    changedSessionIds: readonly string[]
    changedSessions: readonly Session[]
    removedSessionIds: readonly string[]
  }[] = []
  const sessionA = session('session-a', 'First session', 10)
  const sessionB = session('session-b', 'Second session', 11)
  const updatedSessionB = session('session-b', 'Updated session', 12)
  const sessionC = session('session-c', 'New session', 13)
  const updatedSessionC = session('session-c', 'Updated new session', 14)
  const fetcher = vi
    .fn()
    .mockResolvedValueOnce(
      jsonResponse({
        mode: 'full',
        token: 'snapshot-1',
        revision: 1,
        sessions: [sessionA, sessionB],
      }),
    )
    .mockResolvedValueOnce(
      jsonResponse({
        mode: 'delta',
        token: 'snapshot-2',
        revision: 2,
        updatedSessions: [updatedSessionB, sessionC],
        removedSessionIds: ['session-a'],
        sessionOrder: ['session-c', 'session-b'],
      }),
    )
    .mockResolvedValueOnce(
      jsonResponse({
        mode: 'delta',
        token: 'snapshot-3',
        revision: 3,
        updatedSessions: [updatedSessionC],
        removedSessionIds: [],
        sessionOrder: ['session-c', 'session-b'],
      }),
    )
  let currentTime = 1_000
  vi.spyOn(Date, 'now').mockImplementation(() => currentTime)

  const stop = startSessionFeed(
    (response, changedSessionIds, changedSessions, removedSessionIds) => {
      responses.push({
        response,
        changedSessionIds,
        changedSessions,
        removedSessionIds,
      })
      if (responses.length === 1) {
        firstReceived.resolve(undefined)
      } else if (responses.length === 2) {
        secondReceived.resolve(undefined)
      } else {
        thirdReceived.resolve(undefined)
      }
    },
    () => {},
    { fetcher, createEventSource: () => source },
  )

  await firstReceived.promise
  currentTime = 2_000
  source.emit('sessions')
  await secondReceived.promise
  currentTime = 3_000
  source.emit('sessions')
  await thirdReceived.promise
  stop()

  const snapshot = () => ({
    requests: fetcher.mock.calls.map(([url]) => String(url)),
    responses,
  })

  expect(snapshot()).toEqual({
    requests: [
      '/api/sessions',
      '/api/sessions?since=snapshot-1',
      '/api/sessions?since=snapshot-2',
    ],
    responses: [
      {
        response: {
          revision: 1,
          sessions: [sessionA, sessionB],
        },
        changedSessionIds: ['session-a', 'session-b'],
        changedSessions: [sessionA, sessionB],
        removedSessionIds: [],
      },
      {
        response: {
          revision: 2,
          sessions: [sessionC, updatedSessionB],
        },
        changedSessionIds: ['session-b', 'session-c', 'session-a'],
        changedSessions: [updatedSessionB, sessionC],
        removedSessionIds: ['session-a'],
      },
      {
        response: {
          revision: 3,
          sessions: [updatedSessionC, updatedSessionB],
        },
        changedSessionIds: ['session-c'],
        changedSessions: [updatedSessionC],
        removedSessionIds: [],
      },
    ],
  })
  const sessionIdentity = () => [
    responses[1]?.response.sessions[1] === responses[2]?.response.sessions[1],
    responses[0]?.response.sessions[1] !== responses[1]?.response.sessions[1],
    responses[1]?.response.sessions[0] !== responses[2]?.response.sessions[0],
  ]
  expect(sessionIdentity()).toEqual([true, true, true])
})

it('preserves ended-session metadata from the session feed', async () => {
  const source = new FakeEventSource()
  const receivedResponse = deferred<undefined>()
  const endedSession = {
    ...session('ended-session', 'Ended session', 12),
    isEnded: true,
  }
  const responses: unknown[] = []
  const stop = startSessionFeed(
    (response) => {
      responses.push(response)
      receivedResponse.resolve(undefined)
    },
    () => {},
    {
      fetcher: vi
        .fn<typeof fetch>()
        .mockResolvedValue(
          jsonResponse({ revision: 1, sessions: [endedSession] }),
        ),
      createEventSource: () => source,
    },
  )

  await receivedResponse.promise
  stop()

  expect(responses).toEqual([
    {
      revision: 1,
      sessions: [endedSession],
    },
  ])
})

it('validates usage events and reports usage stream errors', () => {
  const source = new FakeEventSource()
  const usage: AgentUsage = {
    sessions: [],
    quotas: { claude: null, codex: null },
  }
  const received: { usage: AgentUsage[]; errors: number } = {
    usage: [],
    errors: 0,
  }
  const fetcher = vi.fn<typeof fetch>(() => new Promise(() => {}))
  const stop = startSessionFeed(
    () => {},
    () => {},
    {
      fetcher,
      createEventSource: () => source,
      onUsage: (nextUsage) => received.usage.push(nextUsage),
      onUsageError: () => {
        received.errors += 1
      },
    },
  )

  source.emit('usage', JSON.stringify(usage))
  source.emit(
    'usage',
    JSON.stringify({ sessions: [], quotas: { claude: null } }),
  )
  source.emit('usage-error', 'Usage is unavailable')
  stop()

  expect(received).toEqual({ usage: [usage], errors: 2 })
})

it('does not mark sessions changed when only the store revision advances', async () => {
  const source = new FakeEventSource()
  const firstReceived = deferred<undefined>()
  const secondReceived = deferred<undefined>()
  const changedSessionIds: string[][] = []
  const sessionA = session('session-a', 'First session', 10)
  const fetcher = vi
    .fn()
    .mockResolvedValueOnce(
      jsonResponse({
        mode: 'full',
        token: 'snapshot-1',
        revision: 1,
        sessions: [sessionA],
      }),
    )
    .mockResolvedValueOnce(
      jsonResponse({
        mode: 'delta',
        token: 'snapshot-2',
        revision: 2,
        updatedSessions: [],
        removedSessionIds: [],
        sessionOrder: ['session-a'],
      }),
    )

  const stop = startSessionFeed(
    (_response, changedIds) => {
      changedSessionIds.push([...changedIds])
      if (changedSessionIds.length === 1) {
        firstReceived.resolve(undefined)
      } else {
        secondReceived.resolve(undefined)
      }
    },
    () => {},
    { fetcher, createEventSource: () => source },
  )

  await firstReceived.promise
  source.emit('sessions')
  await secondReceived.promise
  stop()

  expect(changedSessionIds).toEqual([['session-a'], []])
})

it('preserves a launch ID from a newly started session in the feed', async () => {
  const source = new FakeEventSource()
  const received = deferred<undefined>()
  const launchedSession = {
    ...session('session-launched', 'New session', 0),
    launchId: 'launch-fixture',
  }
  const responses: unknown[] = []
  const stop = startSessionFeed(
    (response) => {
      responses.push(response)
      received.resolve(undefined)
    },
    () => undefined,
    {
      fetcher: vi
        .fn()
        .mockResolvedValue(
          jsonResponse({ revision: 1, sessions: [launchedSession] }),
        ),
      createEventSource: () => source,
    },
  )

  await received.promise
  stop()

  expect(responses).toEqual([{ revision: 1, sessions: [launchedSession] }])
})

it('keeps unchanged session identity across deltas', async () => {
  const source = new FakeEventSource()
  const responseReceived = Array.from({ length: 5 }, () =>
    deferred<undefined>(),
  )
  const responses: unknown[] = []
  const unchangedIdentity: boolean[] = []
  const unchangedSession = session('stable-session', 'Unchanged session', 40)
  let firstSessionFromFeed: unknown
  const fetcher = vi.fn().mockResolvedValueOnce(
    jsonResponse({
      mode: 'full',
      token: 'snapshot-1',
      revision: 1,
      sessions: [unchangedSession],
    }),
  )

  for (let revision = 2; revision <= 5; revision += 1) {
    fetcher.mockResolvedValueOnce(
      jsonResponse({
        mode: 'delta',
        token: `snapshot-${revision.toString()}`,
        revision,
        updatedSessions: [],
        removedSessionIds: [],
        sessionOrder: ['stable-session'],
      }),
    )
  }

  let currentTime = 1_000
  vi.spyOn(Date, 'now').mockImplementation(() => currentTime)

  const stop = startSessionFeed(
    (response) => {
      firstSessionFromFeed ??= response.sessions[0]
      responses.push(response)
      unchangedIdentity.push(response.sessions[0] === firstSessionFromFeed)
      responseReceived[responses.length - 1]?.resolve(undefined)
    },
    () => {},
    { fetcher, createEventSource: () => source },
  )

  await responseReceived[0]?.promise
  for (let responseIndex = 1; responseIndex < 5; responseIndex += 1) {
    currentTime += 2_900
    source.emit('sessions')
    await responseReceived[responseIndex]?.promise
  }
  stop()

  expect(responses).toEqual([
    { revision: 1, sessions: [unchangedSession] },
    { revision: 2, sessions: [unchangedSession] },
    { revision: 3, sessions: [unchangedSession] },
    { revision: 4, sessions: [unchangedSession] },
    { revision: 5, sessions: [unchangedSession] },
  ])
  expect(unchangedIdentity).toEqual([true, true, true, true, true])
})

it('delivers session metadata and enriched pull request status', async () => {
  const source = new FakeEventSource()
  const received = deferred<undefined>()
  const responses: unknown[] = []
  const errors: (string | null)[] = []
  const currentPullRequest = {
    number: 42,
    owner: 'example-org',
    repo: 'example-repo',
    title: 'Show a session pull request summary',
    url: 'https://github.com/example-org/example-repo/pull/42',
    headSha: 'fixture-head-sha',
    state: 'Open',
    ciState: 'Failed',
    isCurrentBranch: true,
  }
  const fetcher = vi.fn().mockResolvedValue(
    jsonResponse({
      revision: 1,
      sessions: [
        {
          id: 'sample-session',
          isPaused: false,
          hasSessionTree: true,
          workType: 'release-guide',
          workTypeNavLabel: 'Guides',
          workTypeDisplay: { icon: 'book', color: '#0c2238' },
          category: 'in_progress',
          activityStatus: 'waiting',
          waitingReason: 'waiting for a synthetic check',
          waitingForBackgroundTasks: true,
          kind: null,
          title: 'Prepare a launch checklist',
          preview: null,
          elapsedSeconds: 8,
          unread: false,
          task: null,
          repo: 'example/service',
          project: 'sample project',
          parent: null,
          ancestorSessionIds: [],
          pullRequest: currentPullRequest,
          pullRequests: [currentPullRequest],
        },
      ],
    }),
  )
  const stop = startSessionFeed(
    (response) => {
      responses.push(response)
      received.resolve(undefined)
    },
    (message) => errors.push(message),
    { fetcher, createEventSource: () => source },
  )

  await received.promise
  stop()

  const snapshot = () => ({ responses, errors, closed: source.closed })

  expect(snapshot()).toEqual({
    responses: [
      {
        revision: 1,
        sessions: [
          {
            id: 'sample-session',
            isPaused: false,
            hasSessionTree: true,
            workType: 'release-guide',
            workTypeNavLabel: 'Guides',
            workTypeDisplay: { icon: 'book', color: '#0c2238' },
            category: 'in_progress',
            activityStatus: 'waiting',
            waitingReason: 'waiting for a synthetic check',
            waitingForBackgroundTasks: true,
            kind: null,
            title: 'Prepare a launch checklist',
            preview: null,
            elapsedSeconds: 8,
            unread: false,
            task: null,
            repo: 'example/service',
            project: 'sample project',
            parent: null,
            ancestorSessionIds: [],
            pullRequest: currentPullRequest,
            pullRequests: [currentPullRequest],
          },
        ],
      },
    ],
    errors: [null],
    closed: true,
  })
})

const untilDoneTarget = {
  id: 'sample-target-id',
  kind: 'github_pull_request',
  reference: '#23',
  title: 'A sample pull request',
  url: 'https://github.com/sample-org/demo-repo/pull/23',
  state: 'waiting',
}

const invalidSessionCases: {
  name: string
  overrides: Record<string, unknown>
}[] = [
  { name: 'a non-boolean paused state', overrides: { isPaused: 'true' } },
  { name: 'a non-boolean ended state', overrides: { isEnded: 'true' } },
  { name: 'a non-boolean closed state', overrides: { isClosed: 'true' } },
  {
    name: 'a work type display without a color',
    overrides: { workTypeDisplay: { icon: 'book' } },
  },
  {
    name: 'a non-boolean sweep-signaled state',
    overrides: { isSweepSignaled: 'true' },
  },
  {
    name: 'an inherited vibe state without an ancestor ID',
    overrides: { isPaused: false, vibeMode: { mode: 'inherited' } },
  },
  {
    name: 'a non-array review document ID list',
    overrides: { reviewDocumentIds: 'fixture-review' },
  },
  {
    name: 'a non-string review document ID',
    overrides: { reviewDocumentIds: ['fixture-review', 7] },
  },
  {
    name: 'a non-boolean until-done needs-action marker',
    overrides: { untilDoneNeedsAction: 'true' },
  },
  {
    name: 'a waiting until-done state without a task ID',
    overrides: {
      untilDone: { waiting: true, targets: [untilDoneTarget] },
    },
  },
  {
    name: 'an until-done target with an unsupported state',
    overrides: {
      untilDone: {
        waiting: true,
        taskId: 'sample-task-id',
        targets: [{ ...untilDoneTarget, state: 'completed' }],
      },
    },
  },
  {
    name: 'an agent wait target with an unsupported state',
    overrides: {
      agentWait: { targets: [{ ...untilDoneTarget, state: 'completed' }] },
    },
  },
  {
    name: 'a non-array waiting item list',
    overrides: { waitingItems: 'Question' },
  },
  {
    name: 'a waiting item without its start',
    overrides: { waitingItems: [{ kind: 'Question' }] },
  },
  {
    name: 'a waiting item whose document has no target',
    overrides: {
      waitingItems: [
        {
          kind: 'Review',
          since: '2030-01-01T10:00:00.000Z',
          document: { id: 'fixture-review', kind: 'pr_draft' },
        },
      ],
    },
  },
]

it.each(invalidSessionCases)(
  'rejects a session with $name',
  async ({ overrides }) => {
    const source = new FakeEventSource()
    const failureReported = deferred<undefined>()
    const errors: (string | null)[] = []
    let delivered = false
    const fetcher = vi.fn().mockResolvedValue(
      jsonResponse({
        revision: 1,
        sessions: [
          {
            id: 'invalid-paused-session',
            category: 'done',
            isPaused: false,
            kind: null,
            title: 'Prepare the next deployment window',
            preview: null,
            elapsedSeconds: 20,
            unread: false,
            task: null,
            repo: 'example/service',
            pullRequest: null,
            ...overrides,
          },
        ],
      }),
    )

    const stop = startSessionFeed(
      () => {
        delivered = true
      },
      (message) => {
        errors.push(message)
        if (
          message === 'Unable to load sessions. Waiting for a stream update…'
        ) {
          failureReported.resolve(undefined)
        }
      },
      {
        fetcher,
        createEventSource: () => source,
      },
    )

    await failureReported.promise
    stop()

    const snapshot = () => ({ delivered, errors, closed: source.closed })
    expect(snapshot()).toEqual({
      delivered: false,
      errors: ['Unable to load sessions. Waiting for a stream update…'],
      closed: true,
    })
  },
)

it.each([
  {
    name: 'a waiting state with saved targets',
    fields: {
      untilDone: {
        waiting: true,
        taskId: 'sample-task-id',
        targets: [untilDoneTarget],
      },
      untilDoneNeedsAction: true,
    },
  },
  {
    name: 'an idle state without targets',
    fields: { untilDone: { waiting: false, targets: [] } },
  },
  {
    name: 'the targets of an agent wait',
    fields: { agentWait: { targets: [untilDoneTarget] } },
  },
  {
    name: 'an agent wait on a pull request that was not found',
    fields: {
      agentWait: {
        targets: [
          { ...untilDoneTarget, state: 'failed', condition: 'not_found' },
        ],
      },
    },
  },
  {
    name: 'open review document IDs',
    fields: { reviewDocumentIds: ['fixture-review-a', 'fixture-review-b'] },
  },
  {
    name: 'waiting items of every shape',
    fields: {
      waitingItems: [
        { kind: 'Question', since: '2030-01-01T10:00:00.000Z' },
        {
          kind: 'Todo',
          title: 'Check the sample page',
          since: '2030-01-01T10:00:00.000Z',
          seq: 3,
        },
        {
          kind: 'Approve',
          since: '2030-01-01T10:00:00.000Z',
          requestId: 'fixture-request',
          tool: 'Bash',
        },
        {
          kind: 'Review',
          since: '2030-01-01T10:00:00.000Z',
          document: { id: 'fixture-review', kind: 'pr_draft', target: {} },
        },
      ],
    },
  },
])('accepts $name in the session feed', async ({ fields }) => {
  const source = new FakeEventSource()
  const received = deferred<undefined>()
  const acceptedSession = {
    ...session('sample-session', 'Sample session', 18),
    ...fields,
  }
  const responses: unknown[] = []
  const stop = startSessionFeed(
    (response) => {
      responses.push(response)
      received.resolve(undefined)
    },
    () => {},
    {
      fetcher: vi
        .fn<typeof fetch>()
        .mockResolvedValue(
          jsonResponse({ revision: 1, sessions: [acceptedSession] }),
        ),
      createEventSource: () => source,
    },
  )

  await received.promise
  stop()

  expect(responses).toEqual([
    {
      revision: 1,
      sessions: [acceptedSession],
    },
  ])
})

it('coalesces session events and refreshes when the stream reconnects', async () => {
  vi.useFakeTimers()
  const sources: FakeEventSource[] = []
  const firstRequestStarted = deferred<undefined>()
  const firstResponse = deferred<Response>()
  const updateReceived = deferred<undefined>()
  const reconnectReceived = deferred<undefined>()
  const responses: unknown[] = []
  const errors: (string | null)[] = []
  const fetcher = vi
    .fn()
    .mockImplementationOnce(() => {
      firstRequestStarted.resolve(undefined)
      return firstResponse.promise
    })
    .mockResolvedValueOnce(
      jsonResponse({
        revision: 6,
        sessions: [
          {
            id: 'session-update',
            isPaused: false,
            category: 'in_progress',
            kind: 'FutureKind',
            title: 'Updated session',
            preview: null,
            elapsedSeconds: 12,
            unread: false,
            task: null,
            project: 'sample project',
            ancestorSessionIds: [],
            parent: null,
            repo: 'example/service',
            pullRequest: null,
          },
          {
            id: 'session-future-category',
            isPaused: false,
            category: 'later',
            kind: 'Question',
            title: 'Session in an unrecognized category',
            preview: null,
            elapsedSeconds: 12,
            unread: false,
            task: null,
            project: 'sample project',
            ancestorSessionIds: [],
            parent: null,
            repo: 'example/service',
            pullRequest: null,
          },
        ],
      }),
    )
    .mockResolvedValueOnce(
      jsonResponse({
        revision: 7,
        sessions: [
          {
            id: 'session-reconnected',
            isPaused: false,
            category: 'needs_action',
            kind: 'Question',
            title: 'Latest session after reconnect',
            preview: 'The stream reconnected.',
            elapsedSeconds: 14,
            unread: true,
            task: {
              id: 'task-reconnected',
              number: 2048,
              title: 'Restore event delivery',
              priority: 1,
            },
            project: 'sample project',
            ancestorSessionIds: [],
            parent: null,
            repo: 'example/service',
            pullRequest: { number: 81, state: 'Open' },
          },
        ],
      }),
    )
  const stop = startSessionFeed(
    (response) => {
      responses.push(response)
      if (response.revision === 6) {
        updateReceived.resolve(undefined)
      } else if (response.revision === 7) {
        reconnectReceived.resolve(undefined)
      }
    },
    (message) => errors.push(message),
    {
      fetcher,
      createEventSource: () => {
        const source = new FakeEventSource()
        sources.push(source)
        return source
      },
    },
  )

  const source = sources[0]
  if (source === undefined) {
    throw new Error('Initial event source was not created')
  }
  await firstRequestStarted.promise
  source.emit('sessions')
  firstResponse.resolve(
    jsonResponse({
      revision: 5,
      sessions: [
        {
          id: 'session-initial',
          isPaused: false,
          category: 'needs_action',
          kind: 'Question',
          title: 'Initial session',
          preview: 'Please review this request.',
          elapsedSeconds: 10,
          unread: true,
          task: {
            id: 'task-initial',
            number: 2047,
            title: 'Review a request',
            priority: 1,
          },
          project: 'sample project',
          ancestorSessionIds: [],
          parent: null,
          repo: 'example/service',
          pullRequest: null,
        },
      ],
    }),
  )
  await updateReceived.promise

  source.emit('error')
  await vi.advanceTimersByTimeAsync(5_000)
  source.emit('open')
  await reconnectReceived.promise
  stop()

  const snapshot = () => [
    responses,
    errors,
    sources.length,
    fetcher.mock.calls.length,
    source.closed,
  ]

  expect(snapshot()).toEqual([
    [
      {
        revision: 5,
        sessions: [
          {
            id: 'session-initial',
            isPaused: false,
            category: 'needs_action',
            kind: 'Question',
            title: 'Initial session',
            preview: 'Please review this request.',
            elapsedSeconds: 10,
            unread: true,
            task: {
              id: 'task-initial',
              number: 2047,
              title: 'Review a request',
              priority: 1,
            },
            project: 'sample project',
            ancestorSessionIds: [],
            parent: null,
            repo: 'example/service',
            pullRequest: null,
          },
        ],
      },
      {
        revision: 6,
        sessions: [
          {
            id: 'session-update',
            isPaused: false,
            category: 'in_progress',
            kind: 'FutureKind',
            title: 'Updated session',
            preview: null,
            elapsedSeconds: 12,
            unread: false,
            task: null,
            project: 'sample project',
            ancestorSessionIds: [],
            parent: null,
            repo: 'example/service',
            pullRequest: null,
          },
          {
            id: 'session-future-category',
            isPaused: false,
            category: 'later',
            kind: 'Question',
            title: 'Session in an unrecognized category',
            preview: null,
            elapsedSeconds: 12,
            unread: false,
            task: null,
            project: 'sample project',
            ancestorSessionIds: [],
            parent: null,
            repo: 'example/service',
            pullRequest: null,
          },
        ],
      },
      {
        revision: 7,
        sessions: [
          {
            id: 'session-reconnected',
            isPaused: false,
            category: 'needs_action',
            kind: 'Question',
            title: 'Latest session after reconnect',
            preview: 'The stream reconnected.',
            elapsedSeconds: 14,
            unread: true,
            task: {
              id: 'task-reconnected',
              number: 2048,
              title: 'Restore event delivery',
              priority: 1,
            },
            project: 'sample project',
            ancestorSessionIds: [],
            parent: null,
            repo: 'example/service',
            pullRequest: { number: 81, state: 'Open' },
          },
        ],
      },
    ],
    [null, null, 'Connection lost. Reconnecting…', null, null],
    1,
    3,
    true,
  ])
})

it('increases reconnect backoff to its cap and resets after open', async () => {
  vi.useFakeTimers()
  const sources: FakeEventSource[] = []
  const responseReceived = Array.from({ length: 3 }, () =>
    deferred<undefined>(),
  )
  const revisions: number[] = []
  const errors: (string | null)[] = []
  const fetcher = vi
    .fn()
    .mockResolvedValueOnce(jsonResponse({ revision: 1, sessions: [] }))
    .mockResolvedValueOnce(jsonResponse({ revision: 2, sessions: [] }))
    .mockResolvedValueOnce(jsonResponse({ revision: 3, sessions: [] }))
  const stop = startSessionFeed(
    (response) => {
      revisions.push(response.revision)
      responseReceived[revisions.length - 1]?.resolve(undefined)
    },
    (message) => errors.push(message),
    {
      fetcher,
      createEventSource: () => {
        const source = new FakeEventSource()
        sources.push(source)
        return source
      },
      reconnectRetryDelayMs: 2_000,
    },
  )

  await responseReceived[0]?.promise
  const retryDelays = [2_000, 4_000, 8_000, 16_000, 32_000, 60_000, 60_000]
  const sourceCountsBeforeReconnect: number[] = []
  const sourceCountsAfterReconnect: number[] = []
  for (const [sourceIndex, retryDelay] of retryDelays.entries()) {
    const closedSource = sources[sourceIndex]
    if (closedSource === undefined) {
      throw new Error('Expected event source was not created')
    }
    closedSource.readyState = 2
    closedSource.emit('error')
    await vi.advanceTimersByTimeAsync(retryDelay - 1)
    sourceCountsBeforeReconnect.push(sources.length)
    await vi.advanceTimersByTimeAsync(1)
    sourceCountsAfterReconnect.push(sources.length)
  }

  const sourceAfterBackoff = sources[retryDelays.length]
  if (sourceAfterBackoff === undefined) {
    throw new Error('Event source was not recreated after backoff')
  }
  sourceAfterBackoff.emit('open')
  await responseReceived[1]?.promise

  sourceAfterBackoff.readyState = 2
  sourceAfterBackoff.emit('error')
  await vi.advanceTimersByTimeAsync(1_999)
  const sourceCountBeforeResetReconnect = sources.length
  await vi.advanceTimersByTimeAsync(1)
  const sourceCountAfterResetReconnect = sources.length
  const sourceAfterReset = sources[retryDelays.length + 1]
  if (sourceAfterReset === undefined) {
    throw new Error('Event source was not recreated after reset')
  }
  sourceAfterReset.emit('open')
  await responseReceived[2]?.promise
  stop()

  const snapshot = () => ({
    revisions,
    errors,
    sourceCountsBeforeReconnect,
    sourceCountsAfterReconnect,
    sourceCountBeforeResetReconnect,
    sourceCountAfterResetReconnect,
    closed: sources.map((source) => source.closed),
    requests: fetcher.mock.calls.length,
  })
  expect(snapshot()).toEqual({
    revisions: [1, 2, 3],
    errors: [
      null,
      'Connection lost. Reconnecting…',
      'Connection lost. Reconnecting…',
      'Connection lost. Reconnecting…',
      'Connection lost. Reconnecting…',
      'Connection lost. Reconnecting…',
      'Connection lost. Reconnecting…',
      'Connection lost. Reconnecting…',
      null,
      null,
      'Connection lost. Reconnecting…',
      null,
      null,
    ],
    sourceCountsBeforeReconnect: [1, 2, 3, 4, 5, 6, 7],
    sourceCountsAfterReconnect: [2, 3, 4, 5, 6, 7, 8],
    sourceCountBeforeResetReconnect: 8,
    sourceCountAfterResetReconnect: 9,
    closed: [true, true, true, true, true, true, true, true, true],
    requests: 3,
  })
})

it('refreshes sessions without reloading after a server restart', async () => {
  const source = new FakeEventSource()
  const initialResponse = deferred<undefined>()
  const reconnectResponse = deferred<undefined>()
  let responseCount = 0
  const fetcher = vi
    .fn()
    .mockResolvedValueOnce(jsonResponse({ revision: 1, sessions: [] }))
    .mockResolvedValueOnce(jsonResponse({ revision: 2, sessions: [] }))
  const stop = startSessionFeed(
    () => {
      responseCount += 1
      if (responseCount === 1) {
        initialResponse.resolve(undefined)
      } else {
        reconnectResponse.resolve(undefined)
      }
    },
    () => {},
    {
      fetcher,
      createEventSource: () => source,
      initialServerVersion: 'fixture-version-current',
      onUpdateAvailable: () => {},
    },
  )

  await initialResponse.promise
  source.emit('version', 'fixture-version-current')
  source.emit('restart')
  source.emit('error')
  source.emit('open')
  await reconnectResponse.promise
  stop()

  const snapshot = () => [fetcher.mock.calls.length, source.closed]
  expect(snapshot()).toEqual([2, true])
})

it('reads the loaded server version from the page meta tag', () => {
  const querySelector = vi.fn((selector: string) =>
    selector === 'meta[name="server-version"]'
      ? { content: 'fixture-version-current' }
      : null,
  )
  vi.stubGlobal('document', { querySelector })
  const source = new FakeEventSource()
  const updates: (string | null)[] = []
  const stop = startSessionFeed(
    () => {},
    () => {},
    {
      fetcher: vi
        .fn()
        .mockResolvedValue(jsonResponse({ revision: 1, sessions: [] })),
      createEventSource: () => source,
      onUpdateAvailable: (version) => updates.push(version),
      visibilityTarget: new FakeVisibilityTarget(),
    },
  )

  source.emit('version', 'fixture-version-next')
  stop()

  const snapshot = () => ({
    metaSelectors: querySelector.mock.calls,
    updates,
  })
  expect(snapshot()).toEqual({
    metaSelectors: [['meta[name="server-version"]']],
    updates: ['fixture-version-next'],
  })
})

it.each([
  {
    scenario: 'the same server version',
    serverVersion: 'fixture-version-current',
    expected: null,
  },
  {
    scenario: 'a different server version',
    serverVersion: 'fixture-version-next',
    expected: 'fixture-version-next',
  },
])(
  'compares $scenario with the page version',
  async ({ serverVersion, expected }) => {
    const source = new FakeEventSource()
    const received = deferred<undefined>()
    const updates: (string | null)[] = []
    const stop = startSessionFeed(
      () => {
        received.resolve(undefined)
      },
      () => {},
      {
        fetcher: vi
          .fn()
          .mockResolvedValue(jsonResponse({ revision: 1, sessions: [] })),
        createEventSource: () => source,
        initialServerVersion: 'fixture-version-current',
        onUpdateAvailable: (version) => updates.push(version),
      },
    )

    source.emit('version', serverVersion)
    await received.promise
    stop()

    expect(updates).toEqual([expected])
  },
)

it('retries a failed session request on the next stream event', async () => {
  vi.useFakeTimers()
  const source = new FakeEventSource()
  const failureReported = deferred<undefined>()
  const retryReceived = deferred<undefined>()
  const revisions: number[] = []
  const errors: (string | null)[] = []
  const fetcher = vi
    .fn()
    .mockResolvedValueOnce(new Response(null, { status: 503 }))
    .mockResolvedValueOnce(
      jsonResponse({
        revision: 8,
        sessions: [
          {
            id: 'session-retried',
            isPaused: false,
            category: 'done',
            kind: 'Stopped',
            title: 'Session after retry',
            preview: null,
            elapsedSeconds: 21,
            unread: false,
            task: null,
            project: 'sample project',
            ancestorSessionIds: [],
            parent: null,
            repo: 'example/service',
            pullRequest: null,
          },
        ],
      }),
    )

  const stop = startSessionFeed(
    (response) => {
      revisions.push(response.revision)
      retryReceived.resolve(undefined)
    },
    (message) => {
      errors.push(message)
      if (message === 'Unable to load sessions. Waiting for a stream update…') {
        failureReported.resolve(undefined)
      }
    },
    {
      fetcher,
      createEventSource: () => source,
    },
  )

  await failureReported.promise
  await vi.advanceTimersByTimeAsync(5_000)
  source.emit('sessions')
  await retryReceived.promise
  stop()

  const snapshot = () => [
    revisions,
    errors,
    fetcher.mock.calls.length,
    source.closed,
  ]

  expect(snapshot()).toEqual([
    [8],
    ['Unable to load sessions. Waiting for a stream update…', null],
    2,
    true,
  ])
})

it('cancels a closed stream reconnect when the page becomes hidden', async () => {
  vi.useFakeTimers()
  const source = new FakeEventSource()
  const visibilityTarget = new FakeVisibilityTarget()
  const failureReported = deferred<undefined>()
  const errors: (string | null)[] = []
  const fetcher = vi.fn().mockRejectedValue(new Error('offline'))
  const stop = startSessionFeed(
    () => {},
    (message) => {
      errors.push(message)
      if (message === 'Unable to load sessions. Waiting for a stream update…') {
        failureReported.resolve(undefined)
      }
    },
    {
      fetcher,
      createEventSource: () => source,
      reconnectRetryDelayMs: 100,
      visibilityTarget,
    },
  )

  await failureReported.promise
  source.readyState = 2
  source.emit('error')
  visibilityTarget.setVisibility('hidden')
  await vi.advanceTimersByTimeAsync(500)
  stop()

  const snapshot = () => ({
    errors,
    requests: fetcher.mock.calls.length,
    sourceClosed: source.closed,
  })
  expect(snapshot()).toEqual({
    errors: [
      'Unable to load sessions. Waiting for a stream update…',
      'Unable to load sessions. Waiting for a stream update…',
      null,
    ],
    requests: 1,
    sourceClosed: true,
  })
})

it.each([
  {
    scenario: 'the same server version',
    resumedServerVersion: 'fixture-version-current',
    expectedUpdates: [null],
  },
  {
    scenario: 'a different server version',
    resumedServerVersion: 'fixture-version-next',
    expectedUpdates: ['fixture-version-next'],
  },
])(
  'checks $scenario after a hidden period',
  async ({ resumedServerVersion, expectedUpdates }) => {
    const visibilityTarget = new FakeVisibilityTarget()
    const sources: FakeEventSource[] = []
    const received = deferred<undefined>()
    const updates: (string | null)[] = []
    const fetcher = vi
      .fn()
      .mockResolvedValue(jsonResponse({ revision: 1, sessions: [] }))
    const stop = startSessionFeed(
      () => {
        received.resolve(undefined)
      },
      () => {},
      {
        fetcher,
        createEventSource: () => {
          const source = new FakeEventSource()
          sources.push(source)
          return source
        },
        initialServerVersion: 'fixture-version-current',
        onUpdateAvailable: (version) => updates.push(version),
        visibilityTarget,
      },
    )

    await received.promise
    visibilityTarget.setVisibility('hidden')
    visibilityTarget.setVisibility('visible')
    sources[1]?.emit('open')
    sources[1]?.emit('version', resumedServerVersion)
    stop()

    expect(updates).toEqual(expectedUpdates)
  },
)

it('waits for visibility before starting the stream when initially hidden', async () => {
  const visibilityTarget = new FakeVisibilityTarget()
  visibilityTarget.setVisibility('hidden')
  const sources: FakeEventSource[] = []
  const received = deferred<undefined>()
  const fetcher = vi
    .fn()
    .mockResolvedValue(jsonResponse({ revision: 1, sessions: [] }))
  const stop = startSessionFeed(
    () => {
      received.resolve(undefined)
    },
    () => {},
    {
      fetcher,
      createEventSource: () => {
        const source = new FakeEventSource()
        sources.push(source)
        return source
      },
      initialServerVersion: 'fixture-version-current',
      visibilityTarget,
    },
  )

  const beforeVisible = {
    connections: sources.length,
    requests: fetcher.mock.calls.length,
  }
  visibilityTarget.setVisibility('visible')
  sources[0]?.emit('open')
  sources[0]?.emit('version', 'fixture-version-current')
  await received.promise
  stop()

  const snapshot = () => ({
    beforeVisible,
    afterVisible: {
      connections: sources.length,
      closed: sources.map((source) => source.closed),
      requests: fetcher.mock.calls.length,
    },
  })
  expect(snapshot()).toEqual({
    beforeVisible: { connections: 0, requests: 0 },
    afterVisible: {
      connections: 1,
      closed: [true],
      requests: 1,
    },
  })
})

it('does not run a queued session refresh after a request finishes while hidden', async () => {
  const visibilityTarget = new FakeVisibilityTarget()
  const sources: FakeEventSource[] = []
  const firstRequestStarted = deferred<undefined>()
  const firstResponse = deferred<Response>()
  const firstResponseApplied = deferred<undefined>()
  const fetcher = vi.fn().mockImplementationOnce(() => {
    firstRequestStarted.resolve(undefined)
    return firstResponse.promise
  })
  const stop = startSessionFeed(
    () => {
      firstResponseApplied.resolve(undefined)
    },
    () => {},
    {
      fetcher,
      createEventSource: () => {
        const source = new FakeEventSource()
        sources.push(source)
        return source
      },
      visibilityTarget,
    },
  )

  await firstRequestStarted.promise
  sources[0]?.emit('sessions')
  visibilityTarget.setVisibility('hidden')
  firstResponse.resolve(jsonResponse({ revision: 1, sessions: [] }))
  await firstResponseApplied.promise
  await Promise.resolve()
  stop()

  const snapshot = () => ({
    requests: fetcher.mock.calls.length,
    closed: sources.map((source) => source.closed),
  })
  expect(snapshot()).toEqual({ requests: 1, closed: [true] })
})
