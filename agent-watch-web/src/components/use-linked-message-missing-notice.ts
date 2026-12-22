import { useCallback, useEffect, useState } from 'react'

import type { LinkedConversationMessage } from '#components/use-conversation-message-highlight'

type MissingLinkedMessage = {
  id: string
  requestId: number
  sessionId: string
}

type UseLinkedMessageMissingNoticeOptions = {
  sessionId: string
  linkedMessage: LinkedConversationMessage | null
}

export function useLinkedMessageMissingNotice({
  sessionId,
  linkedMessage,
}: UseLinkedMessageMissingNoticeOptions) {
  const [missingLinkedMessage, setMissingLinkedMessage] =
    useState<MissingLinkedMessage | null>(null)
  const linkedMessageId = linkedMessage?.id
  const linkedMessageRequestId = linkedMessage?.requestId ?? 0

  useEffect(() => {
    setMissingLinkedMessage(null)
  }, [sessionId])

  useEffect(() => {
    if (linkedMessageId === undefined) return
    setMissingLinkedMessage((current) =>
      current !== null &&
      (current.id !== linkedMessageId ||
        current.requestId !== linkedMessageRequestId)
        ? null
        : current,
    )
  }, [linkedMessageId, linkedMessageRequestId])

  const onMessageMissing = useCallback(
    (messageId: string, requestId: number) => {
      if (
        linkedMessage === null ||
        linkedMessage.id !== messageId ||
        (linkedMessage.requestId ?? 0) !== requestId
      ) {
        return
      }
      setMissingLinkedMessage({
        id: messageId,
        requestId,
        sessionId,
      })
      linkedMessage.onConsumed()
    },
    [linkedMessage, sessionId],
  )
  const dismiss = useCallback(() => {
    setMissingLinkedMessage(null)
  }, [])
  const isMissing =
    missingLinkedMessage?.sessionId === sessionId &&
    (linkedMessage === null ||
      (missingLinkedMessage.id === linkedMessageId &&
        missingLinkedMessage.requestId === linkedMessageRequestId))

  return { dismiss, isMissing, onMessageMissing }
}
