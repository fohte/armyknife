import { useEffect, useRef } from 'react'

import { requestJson } from '#components/conversation-requests'
import { conversationMessageHighlightDurationMs } from '#components/use-conversation-message-highlight'

// How the navigation reaches the own messages that are not loaded.
export type UnloadedOwnMessages = {
  sessionId: string
  // The `/own-message` query for the messages not loaded in that direction, or
  // null when all of them are loaded. `acrossGap` says that the gap of a linked
  // window lies that way.
  query: (direction: 'before' | 'after', acrossGap: boolean) => string | null
  open: (messageId: string) => void
  opening: boolean
  // A link from outside is opening, and takes the place of a key press.
  linkOpening: boolean
  // Changes when what was asked for before is no longer wanted.
  interruptions: { current: number }
  setError: (message: string) => void
}

type UseOwnMessageKeyboardNavigationOptions = {
  isConversationTabActive: boolean
  isMobile: boolean
  scrollRef: { current: HTMLDivElement | null }
  unloaded?: UnloadedOwnMessages | undefined
}

function isOwnMessageResponse(
  value: unknown,
): value is { messageId: string | null } {
  if (typeof value !== 'object' || value === null) return false
  const messageId: unknown = Reflect.get(value, 'messageId')
  return messageId === null || typeof messageId === 'string'
}

export function useOwnMessageKeyboardNavigation({
  isConversationTabActive,
  isMobile,
  scrollRef,
  unloaded,
}: UseOwnMessageKeyboardNavigationOptions) {
  const unloadedRef = useRef(unloaded)
  unloadedRef.current = unloaded
  const sessionId = unloaded?.sessionId

  useEffect(() => {
    if (isMobile || !isConversationTabActive) return

    let highlightedMessage: HTMLElement | null = null
    let highlightTimeout: number | undefined
    // The id, or the element of a message without one.
    let lastTarget: string | HTMLElement | null = null
    let fetching = false
    let disposed = false

    const clearHighlight = () => {
      if (highlightTimeout !== undefined) {
        window.clearTimeout(highlightTimeout)
        highlightTimeout = undefined
      }
      highlightedMessage?.removeAttribute('data-own-message-highlighted')
      highlightedMessage = null
    }

    const moveTo = (message: HTMLElement) => {
      lastTarget = message.dataset['messageId'] ?? message
      message.scrollIntoView({ block: 'center', behavior: 'instant' })
      clearHighlight()
      // Only one message is framed at a time, so drop the frame a link left.
      scrollRef.current
        ?.querySelectorAll('[data-conversation-message-highlighted]')
        .forEach((element) => {
          element.removeAttribute('data-conversation-message-highlighted')
        })
      message.setAttribute('data-own-message-highlighted', 'true')
      highlightedMessage = message
      highlightTimeout = window.setTimeout(() => {
        if (highlightedMessage !== message) return
        message.removeAttribute('data-own-message-highlighted')
        highlightedMessage = null
        highlightTimeout = undefined
      }, conversationMessageHighlightDurationMs)
    }

    const ownMessagesIn = (scrollContainer: HTMLElement) =>
      Array.from(
        scrollContainer.querySelectorAll<HTMLElement>(
          '[data-own-message="true"]',
        ),
      )

    const openUnloaded = (
      source: UnloadedOwnMessages,
      query: string,
      loadedCandidate: HTMLElement | undefined,
    ) => {
      fetching = true
      const askedAt = source.interruptions.current
      const superseded = () =>
        disposed ||
        source.interruptions.current !== askedAt ||
        unloadedRef.current?.linkOpening === true
      void requestJson(
        `/api/sessions/${encodeURIComponent(source.sessionId)}/own-message?${query}`,
        isOwnMessageResponse,
      ).match(
        ({ messageId }) => {
          fetching = false
          const scrollContainer = scrollRef.current
          if (superseded() || scrollContainer === null) return
          if (messageId === null) {
            // The server does not count queued messages, which may be past a gap.
            if (loadedCandidate?.isConnected === true) moveTo(loadedCandidate)
            return
          }
          const loaded = ownMessagesIn(scrollContainer).find(
            (message) => message.dataset['messageId'] === messageId,
          )
          if (loaded !== undefined) {
            moveTo(loaded)
            return
          }
          lastTarget = messageId
          source.open(messageId)
        },
        (requestError) => {
          fetching = false
          if (!superseded()) source.setError(requestError.message)
        },
      )
    }

    const onKeyDown = (event: KeyboardEvent) => {
      if (
        event.defaultPrevented ||
        !event.altKey ||
        event.ctrlKey ||
        event.metaKey ||
        event.shiftKey ||
        (event.key !== 'ArrowUp' && event.key !== 'ArrowDown')
      ) {
        return
      }

      const target = event.target
      if (
        (target instanceof HTMLInputElement ||
          target instanceof HTMLTextAreaElement) &&
        target.value.length > 0
      ) {
        return
      }
      if (
        target instanceof HTMLElement &&
        target.isContentEditable &&
        target.textContent.length > 0
      ) {
        return
      }

      const scrollContainer = scrollRef.current
      const source = unloadedRef.current
      if (scrollContainer === null) return
      if (fetching || source?.opening === true) {
        // Ignored, but the browser must not scroll in its place.
        event.preventDefault()
        return
      }
      const ownMessages = ownMessagesIn(scrollContainer)
      const up = event.key === 'ArrowUp'

      const viewportTop =
        scrollContainer.getBoundingClientRect().top + scrollContainer.clientTop
      const viewportBottom = viewportTop + scrollContainer.clientHeight
      const messageBounds = ownMessages.map((message) =>
        message.getBoundingClientRect(),
      )
      const isVisible = (bounds: DOMRect | undefined) =>
        bounds !== undefined &&
        bounds.bottom > viewportTop &&
        bounds.top < viewportBottom
      const lastTargetIndex = ownMessages.findIndex(
        (message, index) =>
          (message === lastTarget ||
            (typeof lastTarget === 'string' &&
              message.dataset['messageId'] === lastTarget)) &&
          isVisible(messageBounds[index]),
      )
      const referenceIndex =
        lastTargetIndex !== -1
          ? lastTargetIndex
          : messageBounds.findIndex(isVisible)
      const targetIndex =
        referenceIndex !== -1
          ? up
            ? referenceIndex - 1
            : referenceIndex + 1
          : up
            ? messageBounds.findLastIndex(
                (bounds) => bounds.bottom <= viewportTop,
              )
            : messageBounds.findIndex((bounds) => bounds.top >= viewportBottom)
      const message = ownMessages[targetIndex]
      const reference = ownMessages[referenceIndex]

      const gap = scrollContainer.querySelector('.conversation-message-gap')
      const isAhead = (element: Element, from: Element) =>
        (from.compareDocumentPosition(element) &
          (up
            ? Node.DOCUMENT_POSITION_PRECEDING
            : Node.DOCUMENT_POSITION_FOLLOWING)) !==
        0
      // Without an own message on screen, the screen is where the move starts,
      // and a gap that is wholly on it lies either way.
      const isAheadOfScreen = ({ top, bottom }: DOMRect) =>
        up
          ? top < viewportTop || bottom < viewportBottom
          : bottom > viewportBottom || top > viewportTop
      const gapAhead =
        gap !== null &&
        (reference !== undefined
          ? isAhead(gap, reference)
          : isAheadOfScreen(gap.getBoundingClientRect()))

      if (message !== undefined && !(gapAhead && isAhead(message, gap))) {
        event.preventDefault()
        moveTo(message)
        return
      }

      const query = source?.query(up ? 'before' : 'after', gapAhead) ?? null
      if (source === undefined || query === null) return
      event.preventDefault()
      openUnloaded(source, query, message)
    }

    window.addEventListener('keydown', onKeyDown)
    return () => {
      disposed = true
      window.removeEventListener('keydown', onKeyDown)
      clearHighlight()
    }
  }, [isConversationTabActive, isMobile, scrollRef, sessionId])
}
