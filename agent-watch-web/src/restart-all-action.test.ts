import { expect, it } from 'vitest'

import {
  cancelAllRestartsActionOutcome,
  cancelAllRestartsRequestError,
  restartAllActionOutcome,
  restartAllRequestError,
} from '#restart-all-action'

const preview = {
  targets: [{ sessionId: 'session-a' }, { sessionId: 'session-b' }],
  excluded: [{ sessionId: 'session-c', reason: 'The process exited.' }],
  unknown: [{ sessionId: 'session-d', reason: 'The pane is unavailable.' }],
}

it.each([
  {
    name: 'success',
    response: {
      results: [
        { sessionId: 'session-a', outcome: 'restarted' as const },
        { sessionId: 'session-b', outcome: 'scheduled' as const },
        { sessionId: 'session-c', outcome: 'excluded' as const },
      ],
    },
    expected: {
      status: 'restartedAll',
      message: 'Restarted 1 · Scheduled 1 · Excluded 2 · Unknown 1 · Failed 0',
    },
  },
  {
    name: 'partial_failure',
    response: {
      results: [
        { sessionId: 'session-a', outcome: 'restarted' as const },
        { sessionId: 'session-b', outcome: 'failed' as const },
        {
          sessionId: 'session-c',
          outcome: 'failed' as const,
          reason: 'The pane is busy.',
        },
      ],
    },
    expected: {
      status: 'restartAllPartial',
      message: 'Restarted 1 · Scheduled 0 · Excluded 1 · Unknown 1 · Failed 2',
      error: 'session-b: The restart failed. · session-c: The pane is busy.',
      retryable: false,
    },
  },
])('summarizes restart results after $name', ({ response, expected }) => {
  expect(restartAllActionOutcome(preview, response)).toEqual(expected)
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
