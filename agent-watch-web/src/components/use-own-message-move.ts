import { useCallback, useEffect, useRef } from 'react'

import type { OwnMessageEntry } from '#components/own-message-list'
import { conversationMessageHighlightDurationMs } from '#components/use-conversation-message-highlight'

export function ownMessagesIn(scrollContainer: HTMLElement) {
  return Array.from(
    scrollContainer.querySelectorAll<HTMLElement>('[data-own-message="true"]'),
  )
}

export function isOwnMessageElement(
  entry: OwnMessageEntry,
  element: HTMLElement,
) {
  if (entry.element === element) return true
  const id = element.dataset['messageId']
  return id === undefined
    ? entry.id === undefined &&
        String(entry.displayIndex) === element.dataset['conversationIndex']
    : entry.id === id
}

// Moves to an own message, on the page or not, and remembers it as the one that
// the next move starts from.
export function useOwnMessageMove(
  scrollRef: { current: HTMLDivElement | null },
  open: (messageId: string) => void,
) {
  const openRef = useRef(open)
  openRef.current = open
  // The id, or the element of a message without one.
  const lastTargetRef = useRef<string | HTMLElement | null>(null)
  const highlightRef = useRef<{ message: HTMLElement; timeout: number } | null>(
    null,
  )

  const clearHighlight = useCallback(() => {
    const highlight = highlightRef.current
    if (highlight === null) return
    window.clearTimeout(highlight.timeout)
    highlight.message.removeAttribute('data-own-message-highlighted')
    highlightRef.current = null
  }, [])
  useEffect(() => clearHighlight, [clearHighlight])

  const moveTo = useCallback(
    (entry: OwnMessageEntry) => {
      const scrollContainer = scrollRef.current
      if (scrollContainer === null) return
      const message = ownMessagesIn(scrollContainer).find((element) =>
        isOwnMessageElement(entry, element),
      )
      if (message === undefined) {
        if (entry.id === undefined) return
        lastTargetRef.current = entry.id
        openRef.current(entry.id)
        return
      }
      lastTargetRef.current = message.dataset['messageId'] ?? message
      message.scrollIntoView({ block: 'center', behavior: 'instant' })
      clearHighlight()
      // Only one message is framed at a time, so drop the frame a link left.
      scrollContainer
        .querySelectorAll('[data-conversation-message-highlighted]')
        .forEach((element) => {
          element.removeAttribute('data-conversation-message-highlighted')
        })
      message.setAttribute('data-own-message-highlighted', 'true')
      highlightRef.current = {
        message,
        timeout: window.setTimeout(
          clearHighlight,
          conversationMessageHighlightDurationMs,
        ),
      }
    },
    [clearHighlight, scrollRef],
  )

  const isLastTarget = useCallback((element: HTMLElement) => {
    const lastTarget = lastTargetRef.current
    return typeof lastTarget === 'string'
      ? element.dataset['messageId'] === lastTarget
      : element === lastTarget
  }, [])

  return { moveTo, isLastTarget }
}
