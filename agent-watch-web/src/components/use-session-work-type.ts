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
  const [response, setResponse] = useState<WorkTypeResponse | null>(null)
  const [error, setError] = useState<string | null>(null)
  const [pending, setPending] = useState(false)
  const startAsyncAction = useAsyncActionStarter((providerError) => {
    setError(providerError.message)
  })

  useEffect(() => {
    let current = true
    setResponse(null)
    setError(null)
    void loadSessionWorkType(sessionId).match(
      (nextResponse) => {
        if (current) setResponse(nextResponse)
      },
      (requestError) => {
        if (current) setError(requestError.message)
      },
    )
    return () => {
      current = false
    }
  }, [refreshKey, sessionId])

  const setWorkType = useCallback(
    (workType: string | null) => {
      if (pending) return
      setError(null)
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
              setResponse(nextResponse)
              setError(null)
              return { status: 'workTypeSet' as const }
            },
            (requestError) => {
              setError(requestError.message)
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
