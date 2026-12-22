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
  const [pending, setPending] = useState(false)
  const response =
    responseState?.sessionId === sessionId ? responseState.response : null
  const startAsyncAction = useAsyncActionStarter(() => undefined)

  useEffect(() => {
    let current = true
    setResponseState((currentResponse) =>
      currentResponse?.sessionId === sessionId ? currentResponse : null,
    )
    void loadSessionWorkType(sessionId).match(
      (nextResponse) => {
        if (current) setResponseState({ sessionId, response: nextResponse })
      },
      () => {
        if (current) setResponseState(null)
      },
    )
    return () => {
      current = false
    }
  }, [refreshKey, sessionId])

  const setWorkType = useCallback(
    (workType: string | null) => {
      if (pending) return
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
              return { status: 'workTypeSet' as const }
            },
            (requestError) => {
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
    pending,
    setWorkType,
  }
}
