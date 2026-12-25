import { err, ok, type Result } from 'neverthrow'
import { useContext } from 'react'

import {
  AsyncActionFeedbackContext,
  type AsyncActionFeedbackValue,
} from '#async-action-feedback-context'
import {
  isAsyncActionFailureStatus,
  type StartAsyncActionOptions,
} from '#async-action-model'

function useAsyncActionFeedback(): Result<AsyncActionFeedbackValue, Error> {
  const context = useContext(AsyncActionFeedbackContext)
  return context === null
    ? err(
        new Error(
          'useAsyncActionFeedback must be used inside AsyncActionFeedbackProvider',
        ),
      )
    : ok(context)
}

export function useAsyncActionStarter(onProviderError: (error: Error) => void) {
  const feedback = useAsyncActionFeedback()
  return feedback.match(
    ({ start }) => start,
    (error) => (options: StartAsyncActionOptions) => {
      onProviderError(error)
      void options.run(() => undefined)
      return -1
    },
  )
}

export function useOptionalAsyncActionFeedback() {
  return useContext(AsyncActionFeedbackContext)
}

export function useHasFailedAsyncAction() {
  return (
    useOptionalAsyncActionFeedback()?.actions.some((action) =>
      isAsyncActionFailureStatus(action.status),
    ) ?? false
  )
}
