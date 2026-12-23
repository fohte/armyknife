import { afterEach, expect, it, vi } from 'vitest'

import {
  cancelAllRestarts,
  getRestartAllPreview,
  restartAllSessions,
} from '#restart-all-http'

afterEach(() => {
  vi.unstubAllGlobals()
})

it('uses the bulk restart endpoints and sends confirmed target IDs', async () => {
  const responses = [
    {
      targets: [{ sessionId: 'live-session', engine: 'claude' }],
      stopped: [{ sessionId: 'paused-session' }],
      excluded: [{ sessionId: 'stopped-session', reason: 'Process exited.' }],
      unknown: [{ sessionId: 'unknown-session', reason: 'Pane unavailable.' }],
    },
    {
      targets: [{ sessionId: 'claude-session', engine: 'claude' }],
      stopped: [],
      excluded: [],
      unknown: [],
    },
    {
      targets: [{ sessionId: 'codex-session', engine: 'codex' }],
      stopped: [],
      excluded: [],
      unknown: [],
    },
    {
      results: [
        { sessionId: 'live-session', outcome: 'restarted' },
        { sessionId: 'other-session', outcome: 'failed', reason: 'Pane busy.' },
      ],
    },
    {
      results: [{ sessionId: 'paused-session', outcome: 'updatesOnResume' }],
    },
    {
      cancelled: ['scheduled-session'],
      failed: [{ sessionId: 'missing-session', reason: 'Session not found.' }],
    },
  ]
  const requests: Array<{
    url: string
    method: string
    body: string | null
  }> = []
  const fetchMock = vi.fn((input: RequestInfo | URL, init?: RequestInit) => {
    requests.push({
      url:
        typeof input === 'string'
          ? input
          : input instanceof URL
            ? input.href
            : input.url,
      method: init?.method ?? 'GET',
      body: typeof init?.body === 'string' ? init.body : null,
    })
    return Promise.resolve(
      new Response(JSON.stringify(responses.shift()), { status: 200 }),
    )
  })
  vi.stubGlobal('fetch', fetchMock)

  const preview = await getRestartAllPreview()
  const claudePreview = await getRestartAllPreview('claude')
  const codexPreview = await getRestartAllPreview('codex')
  const restarted = await restartAllSessions('whenIdle', ['live-session'])
  const updated = await restartAllSessions('immediate', [], ['paused-session'])
  const canceled = await cancelAllRestarts()

  expect(preview._unsafeUnwrap()).toEqual({
    targets: [{ sessionId: 'live-session', engine: 'claude' }],
    stopped: [{ sessionId: 'paused-session' }],
    excluded: [{ sessionId: 'stopped-session', reason: 'Process exited.' }],
    unknown: [{ sessionId: 'unknown-session', reason: 'Pane unavailable.' }],
  })
  expect(claudePreview._unsafeUnwrap()).toEqual({
    targets: [{ sessionId: 'claude-session', engine: 'claude' }],
    stopped: [],
    excluded: [],
    unknown: [],
  })
  expect(codexPreview._unsafeUnwrap()).toEqual({
    targets: [{ sessionId: 'codex-session', engine: 'codex' }],
    stopped: [],
    excluded: [],
    unknown: [],
  })
  expect(updated._unsafeUnwrap()).toEqual({
    results: [{ sessionId: 'paused-session', outcome: 'updatesOnResume' }],
  })
  expect(restarted._unsafeUnwrap()).toEqual({
    results: [
      { sessionId: 'live-session', outcome: 'restarted' },
      { sessionId: 'other-session', outcome: 'failed', reason: 'Pane busy.' },
    ],
  })
  expect(canceled._unsafeUnwrap()).toEqual({
    cancelled: ['scheduled-session'],
    failed: [{ sessionId: 'missing-session', reason: 'Session not found.' }],
  })
  expect(requests).toEqual([
    { url: '/api/restart-all', method: 'GET', body: null },
    { url: '/api/restart-all?engine=claude', method: 'GET', body: null },
    { url: '/api/restart-all?engine=codex', method: 'GET', body: null },
    {
      url: '/api/restart-all',
      method: 'POST',
      body: JSON.stringify({ mode: 'whenIdle', sessionIds: ['live-session'] }),
    },
    {
      url: '/api/restart-all',
      method: 'POST',
      body: JSON.stringify({
        mode: 'immediate',
        sessionIds: [],
        updateToLatestModel: true,
        stoppedSessionIds: ['paused-session'],
      }),
    },
    { url: '/api/restart-all/cancel', method: 'POST', body: null },
  ])
})

it('rejects malformed preview responses', async () => {
  const fetchMock = vi
    .fn()
    .mockResolvedValueOnce(
      new Response(JSON.stringify({ targets: [] }), { status: 200 }),
    )
  vi.stubGlobal('fetch', fetchMock)

  const preview = await getRestartAllPreview()

  expect(preview._unsafeUnwrapErr().message).toEqual(
    'The server returned an invalid response',
  )
})

it('rejects malformed restart responses', async () => {
  const fetchMock = vi.fn().mockResolvedValueOnce(
    new Response(JSON.stringify({ results: [{ outcome: 'done' }] }), {
      status: 200,
    }),
  )
  vi.stubGlobal('fetch', fetchMock)

  const response = await restartAllSessions('immediate', ['session-a'])

  expect(response._unsafeUnwrapErr().message).toEqual(
    'The server returned an invalid response',
  )
})
