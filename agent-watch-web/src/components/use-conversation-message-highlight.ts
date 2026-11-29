import { useEffect, useRef } from 'react'

import type { ChatItem } from '#types'

export const conversationMessageHighlightDurationMs = 1_500

type UseConversationMessageHighlightOptions = {
  loading: boolean
  messageId: string | null
  messages: readonly ChatItem[]
  onComplete: () => void
  scrollRef: { current: HTMLDivElement | null }
}

export function useConversationMessageHighlight({
  loading,
  messageId,
  messages,
  onComplete,
  scrollRef,
}: UseConversationMessageHighlightOptions) {
  const highlightedMessage = useRef<HTMLElement | null>(null)
  const timeout = useRef<number | null>(null)

  useEffect(
    () => () => {
      if (timeout.current !== null) window.clearTimeout(timeout.current)
      highlightedMessage.current?.removeAttribute(
        'data-conversation-message-highlighted',
      )
    },
    [],
  )

  useEffect(() => {
    if (loading || messageId === null) return

    const target = Array.from(
      scrollRef.current?.querySelectorAll<HTMLElement>('[data-message-id]') ??
        [],
    ).find((element) => element.dataset['messageId'] === messageId)

    if (target !== undefined) {
      if (timeout.current !== null) window.clearTimeout(timeout.current)
      highlightedMessage.current?.removeAttribute(
        'data-conversation-message-highlighted',
      )
      target.scrollIntoView({ block: 'center', behavior: 'instant' })
      target.setAttribute('data-conversation-message-highlighted', 'true')
      highlightedMessage.current = target
      timeout.current = window.setTimeout(() => {
        target.removeAttribute('data-conversation-message-highlighted')
        highlightedMessage.current = null
        timeout.current = null
      }, conversationMessageHighlightDurationMs)
    }

    onComplete()
  }, [loading, messageId, messages, onComplete, scrollRef])
}
