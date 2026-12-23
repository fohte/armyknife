import { expect, it } from 'vitest'

import {
  cancelAllRestartsActionOutcome,
  cancelAllRestartsRequestError,
  restartAllActionOutcome,
  restartAllRequestError,
  restartAllRunningTitle,
} from '#restart-all-action'
import type { RestartAllPreview, RestartAllResponse } from '#restart-all-types'

type Outcome = RestartAllResponse['results'][number]['outcome']

function previewOf(
  targets: string[],
  { excluded = [] as string[], unknown = [] as string[] } = {},
): RestartAllPreview {
  return {
    targets: targets.map((sessionId) => ({ sessionId, engine: 'claude' })),
    stopped: [],
    excluded: excluded.map((sessionId) => ({ sessionId, reason: 'Exited.' })),
    unknown: unknown.map((sessionId) => ({ sessionId, reason: 'No pane.' })),
  }
}

function responseOf(results: [string, Outcome, string?][]): RestartAllResponse {
  return {
    results: results.map(([sessionId, outcome, reason]) => ({
      sessionId,
      outcome,
      ...(reason === undefined ? {} : { reason }),
    })),
  }
}

it.each([
  {
    name: 'restarting with a model update',
    mode: 'immediate' as const,
    preview: previewOf(['a', 'b'], { excluded: ['c'], unknown: ['d'] }),
    response: responseOf([
      ['a', 'restarted'],
      ['b', 'restarted'],
      ['e', 'updatesOnResume'],
      ['f', 'updatesOnResume'],
    ]),
    expected: {
      status: 'restartedAll',
      title: 'Restarted 2 sessions',
      notes: [
        {
          tone: 'body',
          text: '2 stopped sessions get the latest model the next time they resume.',
        },
        { tone: 'muted', text: '1 excluded · 1 unknown' },
      ],
    },
  },
  {
    name: 'restarting one session without an update',
    mode: 'immediate' as const,
    preview: previewOf(['a']),
    response: responseOf([['a', 'restarted']]),
    expected: {
      status: 'restartedAll',
      title: 'Restarted 1 session',
      notes: [],
    },
  },
  {
    name: 'a partial failure',
    mode: 'immediate' as const,
    preview: previewOf(['a', 'b', 'c', 'd'], { excluded: ['e'] }),
    response: responseOf([
      ['a', 'restarted'],
      ['b', 'failed'],
      ['c', 'failed', 'The pane is busy.'],
      ['d', 'excluded'],
      ['f', 'updatesOnResume'],
    ]),
    expected: {
      status: 'restartAllPartial',
      retryable: false,
      title: 'Restarted 1 of 3 sessions',
      notes: [
        {
          tone: 'body',
          text: '1 stopped session gets the latest model the next time it resumes.',
        },
        {
          tone: 'error',
          text: 'b: The restart failed. · c: The pane is busy.',
        },
        { tone: 'muted', text: '2 excluded' },
      ],
    },
  },
  {
    name: 'scheduling while an idle session restarts at once',
    mode: 'whenIdle' as const,
    preview: previewOf(['a', 'b', 'c']),
    response: responseOf([
      ['a', 'scheduled'],
      ['b', 'scheduled'],
      ['c', 'restarted'],
    ]),
    expected: {
      status: 'restartedAll',
      title: '2 sessions restart when idle',
      notes: [{ tone: 'body', text: '1 idle session already restarted.' }],
    },
  },
  {
    name: 'scheduling one session',
    mode: 'whenIdle' as const,
    preview: previewOf(['a']),
    response: responseOf([['a', 'scheduled']]),
    expected: {
      status: 'restartedAll',
      title: '1 session restarts when idle',
      notes: [],
    },
  },
  {
    name: 'a partial scheduling failure',
    mode: 'whenIdle' as const,
    preview: previewOf(['a', 'b']),
    response: responseOf([
      ['a', 'scheduled'],
      ['b', 'failed', 'The pane is busy.'],
    ]),
    expected: {
      status: 'restartAllPartial',
      retryable: false,
      title: '1 of 2 sessions restart when idle',
      notes: [{ tone: 'error', text: 'b: The pane is busy.' }],
    },
  },
  {
    name: 'updating only stopped sessions',
    mode: 'stopped' as const,
    preview: previewOf([]),
    response: responseOf([
      ['a', 'updatesOnResume'],
      ['b', 'updatesOnResume'],
      // A stopped session that was replaced is not reported as excluded.
      ['c', 'excluded'],
    ]),
    expected: {
      status: 'restartedAll',
      title: 'Updated 2 stopped sessions',
      notes: [
        {
          tone: 'body',
          text: 'They stay stopped and get the latest model the next time they resume.',
        },
      ],
    },
  },
  {
    name: 'a partial failure to update stopped sessions',
    mode: 'stopped' as const,
    preview: previewOf([]),
    response: responseOf([
      ['a', 'updatesOnResume'],
      ['b', 'failed', 'session not found'],
    ]),
    expected: {
      status: 'restartAllPartial',
      retryable: false,
      title: 'Updated 1 of 2 stopped sessions',
      notes: [
        {
          tone: 'body',
          text: 'It stays stopped and gets the latest model the next time it resumes.',
        },
        { tone: 'error', text: 'b: session not found' },
      ],
    },
  },
])(
  'summarizes the results of $name',
  ({ mode, preview, response, expected }) => {
    expect(restartAllActionOutcome(mode, preview, response)).toEqual(expected)
  },
)

it('names what is running for each mode', () => {
  expect(
    (['immediate', 'whenIdle', 'stopped'] as const).map(restartAllRunningTitle),
  ).toEqual([
    'Restarting all sessions',
    'Scheduling restarts',
    'Updating stopped sessions',
  ])
})

it('records a failed restart request as an Activity error', () => {
  expect(restartAllRequestError('The request failed.')).toEqual({
    status: 'restartAllFailed',
    error: 'The request failed.',
  })
})

it.each([
  {
    name: 'success',
    response: { cancelled: ['session-a', 'session-c'], failed: [] },
    expected: {
      status: 'canceledAllRestarts',
      message: 'Canceled 2 scheduled restarts · Failed 0',
    },
  },
  {
    name: 'partial_failure',
    response: {
      cancelled: ['session-a'],
      failed: [
        { sessionId: 'session-b', reason: 'The session is unavailable.' },
        { sessionId: 'session-c', reason: 'The session is unavailable.' },
      ],
    },
    expected: {
      status: 'cancelAllRestartsPartial',
      message: 'Canceled 1 scheduled restart · Failed 2',
      error:
        'session-b: The session is unavailable. · session-c: The session is unavailable.',
      retryable: false,
    },
  },
])(
  'summarizes scheduled restart cancellation after $name',
  ({ response, expected }) => {
    expect(cancelAllRestartsActionOutcome(response)).toEqual(expected)
  },
)

it('records a failed cancellation request as an Activity error', () => {
  expect(cancelAllRestartsRequestError('The request failed.')).toEqual({
    status: 'cancelAllRestartsFailed',
    error: 'The request failed.',
  })
})
