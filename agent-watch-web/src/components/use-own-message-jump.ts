import { useCallback, useEffect, useMemo, useRef, useState } from 'react'

import type { LinkedConversationMessage } from '#components/use-conversation-message-highlight'
import { MAX_LINKED_MESSAGE_PAGE_SIZE } from '#components/use-linked-message-window-pagination'
import type { ConversationResponse } from '#types'

type LoadedConversation = {
  conversation: ConversationResponse
  linkedWindow: boolean
  linkedWindowStart: number
  linkedWindowEpoch: string | undefined
  linkedWindowOlderCursor: string | undefined
  linkedWindowMessages: ConversationResponse['messages']
  newerPosition: () => { from: number; epoch: string | undefined }
}

function positionQuery(
  direction: 'before' | 'after',
  index: number,
  epoch: string | undefined,
) {
  const query = `${direction}=${String(index)}`
  return epoch === undefined
    ? query
    : `${query}&epoch=${encodeURIComponent(epoch)}`
}

// The positions are those that the pages of `/messages` are asked with.
export function ownMessageQuery(
  direction: 'before' | 'after',
  acrossGap: boolean,
  loaded: LoadedConversation,
): string | null {
  if (direction === 'after') {
    // The latest messages are always loaded, so only a gap hides newer ones.
    if (!acrossGap) return null
    const { from, epoch } = loaded.newerPosition()
    return positionQuery(direction, from, epoch)
  }
  if (loaded.linkedWindow && !acrossGap) {
    const hasOlder =
      loaded.linkedWindowStart > 0 ||
      loaded.linkedWindowOlderCursor !== undefined ||
      // A full window drops its cursor while older messages remain.
      loaded.linkedWindowMessages.length >= MAX_LINKED_MESSAGE_PAGE_SIZE
    return hasOlder
      ? positionQuery(
          direction,
          loaded.linkedWindowStart,
          loaded.linkedWindowEpoch,
        )
      : null
  }
  const { start, epoch, olderCursor } = loaded.conversation
  const hasOlder = start > 0 || (epoch !== undefined && olderCursor != null)
  return acrossGap || hasOlder ? positionQuery(direction, start, epoch) : null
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
