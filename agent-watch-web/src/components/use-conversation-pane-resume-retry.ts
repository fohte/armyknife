import { useCallback, useRef, useState } from 'react'

import { useOptionalAsyncActionFeedback } from '#async-action-feedback'
import type { AsyncActionOutcome } from '#async-action-model'
import type { useSessionOperations } from '#session-operation-context'
import { createSessionOperation } from '#session-operations'

type UseConversationPaneResumeRetryOptions = {
  sessionId: string
  sessionTitle: string
  timelineIndex: number
  refreshActions: () => Promise<boolean>
  setError: (error: string | null) => void
  run: ReturnType<typeof useSessionOperations>['run']
}

export function useConversationPaneResumeRetry({
  sessionId,
  sessionTitle,
  timelineIndex,
  refreshActions,
  setError,
  run,
}: UseConversationPaneResumeRetryOptions) {
  const actionFeedback = useOptionalAsyncActionFeedback()
  const [isRetrying, setIsRetrying] = useState(false)
  const inFlight = useRef(new Map<string, Promise<AsyncActionOutcome>>())
  const currentSessionId = useRef(sessionId)
  currentSessionId.current = sessionId

  const retryResume = useCallback(() => {
    const operationResult = createSessionOperation(sessionId, 'resume/retry')
    if (operationResult.isErr()) {
      setError(operationResult.error.message)
      return Promise.resolve(false)
    }
    const operation = operationResult.value
    const runRetry = (): Promise<AsyncActionOutcome> => {
      const currentAttempt = inFlight.current.get(sessionId)
      if (currentAttempt !== undefined) return currentAttempt
      setIsRetrying(true)
      const attempt = (async (): Promise<AsyncActionOutcome> => {
        const result = await run(operation)
        if (result.isOk()) await refreshActions()
        return result.match(
          () => ({ status: 'resumeRetried' }),
          (requestError) => ({
            status: 'resumeRetryFailed',
            error: requestError.message,
          }),
        )
      })()
      inFlight.current.set(sessionId, attempt)
      void attempt.then(() => {
        if (inFlight.current.get(sessionId) === attempt) {
          inFlight.current.delete(sessionId)
        }
        if (currentSessionId.current === sessionId) setIsRetrying(false)
      })
      return attempt
    }

    if (actionFeedback !== null) {
      actionFeedback.start({
        kind: 'resume_retry',
        sessionId,
        sessionTitle,
        timelineIndex,
        run: runRetry,
        onRetry: (retry) => {
          retry()
        },
      })
    }
    return runRetry().then((outcome) => outcome.status === 'resumeRetried')
  }, [
    actionFeedback,
    refreshActions,
    run,
    sessionId,
    sessionTitle,
    setError,
    timelineIndex,
  ])

  return {
    retryResume,
    isRetrying: isRetrying && inFlight.current.has(sessionId),
  }
}
