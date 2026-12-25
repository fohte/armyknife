import { useEffect, useRef } from 'react'

import { parseCardMessageId } from '#card-references'
import { isOwnMessageJump } from '#components/use-own-message-jump'
import type { ChatItem } from '#types'

export const conversationMessageHighlightDurationMs = 1_500

// The message or card that a link to `id` points at.
function findLinkTarget(
  container: HTMLElement | null,
  sessionId: string,
  id: string,
): HTMLElement | undefined {
  const card = parseCardMessageId(id)
  const selector =
    card === null ? '[data-message-id]' : '[data-conversation-card-id]'
  const cardId =
    card === null ? null : JSON.stringify([sessionId, card.type, card.seq])
  return Array.from(
    container?.querySelectorAll<HTMLElement>(selector) ?? [],
  ).find((element) =>
    cardId === null
      ? element.dataset['messageId'] === id
      : element.dataset['conversationCardId'] === cardId,
  )
}

export type LinkedConversationMessage = {
  id: string
  onConsumed: () => void
  requestId?: number
  // Set on a keyboard jump, which is dropped when its message cannot be fetched.
  onLookupFailed?: () => void
}

type UseConversationMessageHighlightOptions = {
  sessionId: string
  loading: boolean
  linkedMessageLookupPending: boolean
  linkedMessageLookupFailed: boolean
  linkedMessage: LinkedConversationMessage | null
  messages: readonly ChatItem[]
  scrollRef: { current: HTMLDivElement | null }
  // Scrolls to an own message opened by a move.
  placeOwnMessage: (message: HTMLElement) => void
}

export function useConversationMessageHighlight({
  sessionId,
  loading,
  linkedMessageLookupPending,
  linkedMessageLookupFailed,
  linkedMessage,
  messages,
  scrollRef,
  placeOwnMessage,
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
        if (isOwnMessageJump(linkedMessage)) placeOwnMessage(target)
        else target.scrollIntoView({ block: 'center', behavior: 'instant' })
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
    const target = findLinkTarget(
      scrollRef.current,
      sessionId,
      linkedMessage.id,
    )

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
    sessionId,
    loading,
    linkedMessage,
    linkedMessageLookupPending,
    linkedMessageLookupFailed,
    messages,
    scrollRef,
    placeOwnMessage,
  ])
}
