import { useCallback, useEffect, useMemo, useRef, useState } from 'react'

import type { LinkedConversationMessage } from '#components/use-conversation-message-highlight'

// Tells a jump made here apart from a link from outside.
export function isOwnMessageJump({ requestId = 0 }: LinkedConversationMessage) {
  return requestId < 0
}

// Opens an own message that is not loaded the way a link to it would, without
// an entry in the browser history. A link from outside takes its place.
export function useOwnMessageJump(
  sessionId: string,
  linkedMessage: LinkedConversationMessage | null,
) {
  const [jump, setJump] = useState<{
    sessionId: string
    id: string
    requestId: number
  } | null>(null)
  // Negative, so that it matches no request of a link from outside.
  const lastRequestId = useRef(0)
  // Counts what gives up a key press that has not been answered yet.
  const interruptions = useRef(0)

  useEffect(() => {
    setJump(null)
  }, [sessionId])
  useEffect(() => {
    if (linkedMessage === null) return
    interruptions.current += 1
    setJump(null)
  }, [linkedMessage])

  const open = useCallback(
    (id: string) => {
      lastRequestId.current -= 1
      setJump({ sessionId, id, requestId: lastRequestId.current })
    },
    [sessionId],
  )
  const cancel = useCallback(() => {
    interruptions.current += 1
    setJump(null)
  }, [])
  const jumpMessage = useMemo(
    () =>
      jump === null || jump.sessionId !== sessionId
        ? null
        : {
            id: jump.id,
            requestId: jump.requestId,
            onConsumed: cancel,
            onLookupFailed: cancel,
          },
    [cancel, jump, sessionId],
  )

  return {
    linkedMessage: linkedMessage ?? jumpMessage,
    open,
    cancel,
    interruptions,
    opening: linkedMessage === null && jumpMessage !== null,
  }
}
