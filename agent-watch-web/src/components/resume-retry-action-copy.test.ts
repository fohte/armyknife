import { expect, it } from 'vitest'

import {
  type AsyncAction,
  isAsyncActionFailureStatus,
  runningStatusFor,
} from '#async-action-model'
import { copyAsyncAction } from '#components/async-action-item-copy'

const action = (status: AsyncAction['status']): AsyncAction => ({
  id: 1,
  kind: 'resume_retry',
  sessionId: 'fixture-session',
  sessionTitle: 'Sample task',
  status,
  createdAt: 0,
})

it('reports resume retry in Activity and toast copy', () => {
  const retryCopy = () => ({
    runningStatus: runningStatusFor('resume_retry'),
    runningCopy: copyAsyncAction(action('retryingResume')),
    successCopy: copyAsyncAction(action('resumeRetried')),
    failureCopy: copyAsyncAction(action('resumeRetryFailed')),
    failure: isAsyncActionFailureStatus('resumeRetryFailed'),
  })
  expect(retryCopy()).toEqual({
    runningStatus: 'retryingResume',
    runningCopy: {
      title: 'Retrying session resume',
      line: 'Retrying session resume…',
      icon: 'running',
    },
    successCopy: {
      title: 'Session resume retried',
      line: 'Session resume retried',
      icon: 'success',
    },
    failureCopy: {
      title: 'Session resume retry failed',
      line: 'Session resume retry failed',
      icon: 'failure',
    },
    failure: true,
  })
})
