import { useEffect, useRef } from 'react'

import type { ChatItem } from '#types'

export const conversationMessageHighlightDurationMs = 1_500

export type LinkedConversationMessage = {
  id: string
  onConsumed: () => void
  requestId?: number
}

type UseConversationMessageHighlightOptions = {
  loading: boolean
  linkedMessageLookupPending: boolean
  linkedMessageLookupFailed: boolean
  linkedMessage: LinkedConversationMessage | null
  messages: readonly ChatItem[]
  scrollRef: { current: HTMLDivElement | null }
}

export function useConversationMessageHighlight({
  loading,
  linkedMessageLookupPending,
  linkedMessageLookupFailed,
  linkedMessage,
  messages,
  scrollRef,
}: UseConversationMessageHighlightOptions) {
  const highlightedMessage = useRef<HTMLElement | null>(null)
  const timeout = useRef<number | null>(null)
  const handledMessageId = useRef<string | null>(null)

  useEffect(
    () => () => {
      if (timeout.current !== null) window.clearTimeout(timeout.current)
      timeout.current = null
      highlightedMessage.current?.removeAttribute(
        'data-conversation-message-highlighted',
      )
    },
    [],
  )

  useEffect(() => {
    if (linkedMessage === null) {
      handledMessageId.current = null
      return
    }
    if (loading) return

    const activateHighlight = (target: HTMLElement, shouldScroll: boolean) => {
      if (timeout.current !== null) window.clearTimeout(timeout.current)
      highlightedMessage.current?.removeAttribute(
        'data-conversation-message-highlighted',
      )
      if (shouldScroll) {
        target.scrollIntoView({ block: 'center', behavior: 'instant' })
      }
      target.setAttribute('data-conversation-message-highlighted', 'true')
      highlightedMessage.current = target
      timeout.current = window.setTimeout(() => {
        target.removeAttribute('data-conversation-message-highlighted')
        if (highlightedMessage.current === target) {
          highlightedMessage.current = null
        }
        timeout.current = null
      }, conversationMessageHighlightDurationMs)
    }

    if (handledMessageId.current === linkedMessage.id) {
      const target = highlightedMessage.current
      if (
        target !== null &&
        !target.hasAttribute('data-conversation-message-highlighted')
      ) {
        activateHighlight(target, false)
      }
      return
    }
    const target = Array.from(
      scrollRef.current?.querySelectorAll<HTMLElement>('[data-message-id]') ??
        [],
    ).find((element) => element.dataset['messageId'] === linkedMessage.id)

    if (
      target === undefined &&
      (linkedMessageLookupPending || linkedMessageLookupFailed)
    ) {
      return
    }
    handledMessageId.current = linkedMessage.id
    if (target !== undefined) {
      activateHighlight(target, true)
    }

    linkedMessage.onConsumed()
  }, [
    loading,
    linkedMessage,
    linkedMessageLookupPending,
    linkedMessageLookupFailed,
    messages,
    scrollRef,
  ])
}
