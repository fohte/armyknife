import { afterEach, expect, it, vi } from 'vitest'

import { getWaitCandidates } from '#wait-candidates-api'

afterEach(() => {
  vi.unstubAllGlobals()
})

it('loads related and search candidates for a session', async () => {
  const fetchMock = vi.fn<typeof fetch>().mockResolvedValue(
    new Response(
      JSON.stringify({
        related: [
          {
            kind: 'task',
            reference: 'fixture-task-id',
            title: 'Complete a sample task',
            state: 'in_progress',
            isResolved: false,
          },
          {
            kind: 'pull_request',
            reference: 'https://github.com/example-org/sample-repo/pull/24',
            title: 'Review a sample change',
            state: 'open',
            isResolved: false,
          },
          {
            kind: 'issue',
            reference: 'https://github.com/example-org/sample-repo/issues/29',
            title: 'Track a sample concern',
            state: 'open',
            isResolved: false,
          },
        ],
        search: [
          {
            kind: 'task',
            reference: 'fixture-search-task-id',
            title: 'Search result task',
            state: 'todo',
            isResolved: false,
          },
        ],
      }),
      { status: 200 },
    ),
  )
  vi.stubGlobal('fetch', fetchMock)

  const result = await getWaitCandidates('fixture-session', '  sample change  ')

  const response = result.match(
    (value) => value,
    (error) => error.message,
  )
  const snapshot = () => ({
    request: fetchMock.mock.calls,
    response,
  })
  expect(snapshot()).toEqual({
    request: [
      ['/api/sessions/fixture-session/wait-candidates?q=sample+change'],
    ],
    response: {
      related: [
        {
          kind: 'task',
          reference: 'fixture-task-id',
          title: 'Complete a sample task',
          state: 'in_progress',
          isResolved: false,
        },
        {
          kind: 'pull_request',
          reference: 'https://github.com/example-org/sample-repo/pull/24',
          title: 'Review a sample change',
          state: 'open',
          isResolved: false,
        },
        {
          kind: 'issue',
          reference: 'https://github.com/example-org/sample-repo/issues/29',
          title: 'Track a sample concern',
          state: 'open',
          isResolved: false,
        },
      ],
      search: [
        {
          kind: 'task',
          reference: 'fixture-search-task-id',
          title: 'Search result task',
          state: 'todo',
          isResolved: false,
        },
      ],
    },
  })
})

it('rejects wait candidate responses with an invalid target kind', async () => {
  const fetchMock = vi.fn<typeof fetch>().mockResolvedValue(
    new Response(
      JSON.stringify({
        related: [
          {
            kind: 'session',
            reference: 'fixture-session',
            title: 'A related session',
            state: 'working',
            isResolved: false,
          },
        ],
        search: [],
      }),
      { status: 200 },
    ),
  )
  vi.stubGlobal('fetch', fetchMock)

  const result = await getWaitCandidates('fixture-session', '')

  expect(
    result.match(
      () => 'loaded',
      (error) => error.message,
    ),
  ).toBe('The server returned an invalid response')
})
