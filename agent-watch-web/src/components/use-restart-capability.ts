import { useEffect, useState } from 'react'

import { isSessionActions } from '#components/conversation-pane-response'
import { requestJson } from '#components/conversation-requests'

// Asks the server whether the session can restart; false until it answers.
export function useRestartCapability(sessionId: string | null) {
  const [restartCapability, setRestartCapability] = useState<{
    sessionId: string
    available: boolean
  } | null>(null)

  useEffect(() => {
    if (sessionId === null) {
      setRestartCapability(null)
      return
    }

    let isCurrent = true
    setRestartCapability(null)
    void requestJson(
      `/api/sessions/${encodeURIComponent(sessionId)}/actions`,
      isSessionActions,
    ).match(
      (actions) => {
        if (isCurrent) {
          setRestartCapability({
            sessionId,
            available: actions.restart === true,
          })
        }
      },
      () => {
        if (isCurrent) {
          setRestartCapability({ sessionId, available: false })
        }
      },
    )

    return () => {
      isCurrent = false
    }
  }, [sessionId])

  return (
    restartCapability?.sessionId === sessionId && restartCapability.available
  )
}
