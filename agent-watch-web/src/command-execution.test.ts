import { ok } from 'neverthrow'
import { afterEach, expect, it, vi } from 'vitest'

import { createCommandCancel, executeCommands } from '#command-execution'
import { createCommandRunTracker } from '#command-runs'
import type { SessionOperation } from '#session-operations'

afterEach(() => {
  vi.unstubAllGlobals()
})

type Reply = 'offline' | { status: number; body: unknown }

const running: Reply = { status: 200, body: { status: 'running' } }
const execution = { exitCode: 124, succeeded: false }
const finished: Reply = {
  status: 200,
  body: { status: 'finished', ...execution, timedOut: false },
}

function offline(count: number) {
  return Array<Reply>(count).fill('offline')
}

it.each<{
  name: string
  replies: Reply[]
  result: unknown
  requestCount: number
  retryCount: number
}>([
  {
    name: 'asks again once the run is off the list',
    replies: [running, running, finished],
    result: { execution },
    requestCount: 3,
    retryCount: 0,
  },
  {
    name: 'recovers when network errors never reach thirty in a row',
    replies: [...offline(29), running, ...offline(29), finished],
    result: { execution },
    requestCount: 60,
    retryCount: 58,
  },
  {
    name: 'gives up after thirty network errors in a row',
    replies: offline(30),
    result: { error: 'offline' },
    requestCount: 30,
    retryCount: 29,
  },
  {
    name: 'asks again while a proxy cannot reach watch-web',
    replies: [{ status: 502, body: {} }, finished],
    result: { execution },
    requestCount: 2,
    retryCount: 1,
  },
  {
    name: 'reports the server error without retrying',
    replies: [
      {
        status: 404,
        body: {
          error:
            'the result of this command is no longer tracked; check the conversation',
        },
      },
    ],
    result: {
      error:
        'the result of this command is no longer tracked; check the conversation',
    },
    requestCount: 1,
    retryCount: 0,
  },
  {
    name: 'reports a cancelled run',
    replies: [{ status: 200, body: { status: 'cancelled' } }],
    result: { execution: { cancelled: true } },
    requestCount: 1,
    retryCount: 0,
  },
  {
    name: 'reports a cancelled run whose result is not delivered',
    replies: [
      { status: 200, body: { status: 'cancelled', undelivered: true } },
    ],
    result: { execution: { cancelled: true, undelivered: true } },
    requestCount: 1,
    retryCount: 0,
  },
  {
    name: 'reports why the run failed',
    replies: [
      { status: 200, body: { status: 'failed', error: 'session has ended' } },
    ],
    result: { error: 'session has ended' },
    requestCount: 1,
    retryCount: 0,
  },
])('$name', async ({ replies, result, requestCount, retryCount }) => {
  const realSetTimeout = setTimeout
  const delays: number[] = []
  vi.stubGlobal('setTimeout', (callback: () => void, delay: number) => {
    delays.push(delay)
    return realSetTimeout(callback, 0)
  })
  const urls: string[] = []
  const tracker = createCommandRunTracker()
  vi.stubGlobal('fetch', (url: string) => {
    const reply = replies[urls.length] ?? 'offline'
    urls.push(url)
    // Every list here comes without the run, so the next request follows.
    if (reply !== 'offline') tracker.receive([], () => undefined)
    return reply === 'offline'
      ? Promise.reject(new Error('offline'))
      : Promise.resolve(Response.json(reply.body, { status: reply.status }))
  })
  const operations: SessionOperation[] = []

  const actual = await executeCommands(
    (operation) => {
      operations.push(operation)
      return Promise.resolve(ok({ runId: 'run-1' }))
    },
    tracker,
    {
      sessionId: 'sample-session',
      messageText: 'Run `! printf safe`.',
      commands: ['printf safe'],
    },
  ).match(
    (value) => ({ execution: value }),
    (error) => ({ error: error.message }),
  )

  const getObserved = () => ({ result: actual, operations, urls, delays })
  expect(getObserved()).toEqual({
    result,
    operations: [
      {
        type: 'command_execute',
        sessionId: 'sample-session',
        messageText: 'Run `! printf safe`.',
        commands: ['printf safe'],
      },
    ],
    urls: Array<string>(requestCount).fill(
      '/api/sessions/sample-session/commands/runs/run-1',
    ),
    delays: Array<number>(retryCount).fill(1000),
  })
})

const listedRun = (cancelling: boolean) => ({
  runId: 'run-1',
  sessionId: 'sample-session',
  sessionTitle: 'Sample session',
  messageText: 'Run `! printf safe`.',
  commands: ['printf safe'],
  startedAt: 1_000,
  cancelling,
})

const cancelUrl = '/api/sessions/sample-session/commands/runs/run-1/cancel'

it.each<{
  name: string
  steps: ('cancel' | 'started' | 'listedCancelling')[]
  status: number
  changes: boolean[]
  urls: string[]
}>([
  {
    name: 'sends a Cancel pressed before the run ID once the ID arrives',
    steps: ['cancel', 'started'],
    status: 200,
    changes: [true],
    urls: [cancelUrl],
  },
  {
    name: 'sends one request for two presses',
    steps: ['started', 'cancel', 'cancel'],
    status: 200,
    changes: [true],
    urls: [cancelUrl],
  },
  {
    name: 'follows a cancel from another page without sending one',
    steps: ['started', 'listedCancelling', 'cancel'],
    status: 200,
    changes: [true],
    urls: [],
  },
  {
    name: 'goes back to running when the server refuses',
    steps: ['started', 'cancel'],
    status: 404,
    changes: [true, false],
    urls: [cancelUrl],
  },
])('$name', async ({ steps, status, changes, urls }) => {
  const requested: string[] = []
  vi.stubGlobal('fetch', (url: string) => {
    requested.push(url)
    return Promise.resolve(Response.json({}, { status }))
  })
  const tracker = createCommandRunTracker()
  const seen: boolean[] = []
  const cancel = createCommandCancel(
    tracker,
    'sample-session',
    (cancelling) => {
      seen.push(cancelling)
    },
  )
  const run = {
    cancel: () => {
      cancel.cancel()
    },
    started: () => {
      cancel.started('run-1')
    },
    listedCancelling: () => {
      tracker.receive([listedRun(true)], () => undefined)
    },
  }

  for (const step of steps) run[step]()

  // A refusal arrives only after its response is read.
  const snapshot = () => ({ changes: seen, urls: requested })
  await vi.waitFor(() => {
    expect(snapshot()).toEqual({ changes, urls })
  })
})
