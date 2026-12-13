import { useCallback, useEffect, useState } from 'react'

import { useAsyncActionStarter } from '#async-action-feedback'
import {
  loadSessionWorkType,
  updateSessionWorkType,
  type WorkTypeResponse,
} from '#work-type-api'

export function useSessionWorkType({
  sessionId,
  sessionTitle,
  refreshKey,
}: {
  sessionId: string
  sessionTitle: string
  refreshKey: number
}) {
  const [responseState, setResponseState] = useState<{
    sessionId: string
    response: WorkTypeResponse
  } | null>(null)
  const [errorState, setErrorState] = useState<{
    sessionId: string
    error: string
  } | null>(null)
  const [pending, setPending] = useState(false)
  const response =
    responseState?.sessionId === sessionId ? responseState.response : null
  const error = errorState?.sessionId === sessionId ? errorState.error : null
  const startAsyncAction = useAsyncActionStarter((providerError) => {
    setErrorState({ sessionId, error: providerError.message })
  })

  useEffect(() => {
    let current = true
    setResponseState((currentResponse) =>
      currentResponse?.sessionId === sessionId ? currentResponse : null,
    )
    setErrorState(null)
    void loadSessionWorkType(sessionId).match(
      (nextResponse) => {
        if (current) setResponseState({ sessionId, response: nextResponse })
      },
      (requestError) => {
        if (current) {
          setResponseState(null)
          setErrorState({ sessionId, error: requestError.message })
        }
      },
    )
    return () => {
      current = false
    }
  }, [refreshKey, sessionId])

  const setWorkType = useCallback(
    (workType: string | null) => {
      if (pending) return
      setErrorState(null)
      startAsyncAction({
        kind: 'work_type',
        sessionId,
        sessionTitle,
        ...(workType === null ? {} : { workTypeName: workType }),
        run: async () => {
          setPending(true)
          const result = await updateSessionWorkType(sessionId, workType)
          setPending(false)
          return result.match(
            (nextResponse) => {
              setResponseState({ sessionId, response: nextResponse })
              setErrorState(null)
              return { status: 'workTypeSet' as const }
            },
            (requestError) => {
              setErrorState({ sessionId, error: requestError.message })
              return {
                status: 'workTypeFailed' as const,
                error: requestError.message,
              }
            },
          )
        },
      })
    },
    [pending, sessionId, sessionTitle, startAsyncAction],
  )

  return {
    status: response?.status ?? null,
    workTypes: response?.workTypes ?? [],
    skillModifiedAt: response?.skillModifiedAt ?? null,
    error,
    pending,
    setWorkType,
  }
}
