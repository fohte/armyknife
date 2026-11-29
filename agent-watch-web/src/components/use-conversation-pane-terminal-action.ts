import { useCallback, useEffect, useRef, useState } from 'react'

import type { useSessionOperations } from '#session-operation-context'
import type { OpenInTerminalStatus } from '#types'

type UseConversationPaneTerminalActionOptions = {
  sessionId: string
  currentSessionId: { current: string }
  run: ReturnType<typeof useSessionOperations>['run']
}

export function useConversationPaneTerminalAction({
  sessionId,
  currentSessionId,
  run,
}: UseConversationPaneTerminalActionOptions) {
  const [openInTerminalStatus, setOpenInTerminalStatus] =
    useState<OpenInTerminalStatus>(null)
  const openInTerminalTimer = useRef<number | null>(null)
  const clearOpenInTerminalTimer = useCallback(() => {
    if (openInTerminalTimer.current !== null) {
      window.clearTimeout(openInTerminalTimer.current)
      openInTerminalTimer.current = null
    }
  }, [])

  useEffect(() => {
    setOpenInTerminalStatus(null)
    clearOpenInTerminalTimer()
    return clearOpenInTerminalTimer
  }, [clearOpenInTerminalTimer, sessionId])

  const onOpenInTerminal = useCallback(() => {
    const requestedSessionId = sessionId
    clearOpenInTerminalTimer()
    void run({ type: 'focus', sessionId: requestedSessionId }).then(
      (result) => {
        result.match(
          () => {
            if (currentSessionId.current !== requestedSessionId) return
            setOpenInTerminalStatus({ state: 'success' })
            openInTerminalTimer.current = window.setTimeout(() => {
              if (currentSessionId.current === requestedSessionId) {
                setOpenInTerminalStatus(null)
              }
              openInTerminalTimer.current = null
            }, 3_000)
          },
          (requestError) => {
            if (currentSessionId.current !== requestedSessionId) return
            setOpenInTerminalStatus({
              state: 'error',
              message: requestError.message,
            })
          },
        )
      },
    )
  }, [clearOpenInTerminalTimer, currentSessionId, run, sessionId])

  return { onOpenInTerminal, openInTerminalStatus }
}
