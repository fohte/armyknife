import { useEffect, useRef } from 'react'

import type { OwnMessages } from '#components/own-message-list'
import { ownMessageTarget } from '#components/own-message-target'
import {
  ownMessagesIn,
  useOwnMessageMove,
} from '#components/use-own-message-move'

// How the navigation reaches the own messages that are not loaded.
export type OwnMessageSource = {
  sessionId: string
  read: () => OwnMessages
  // Asks for the part of the list before the latest side, and resolves to the
  // message of the error if it fails.
  load: () => Promise<string | null>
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
  source?: OwnMessageSource | undefined
}

// Everything is loaded, so the messages on the page are the whole list.
function ownMessagesOnPage(scrollContainer: HTMLElement): OwnMessages {
  return {
    entries: ownMessagesIn(scrollContainer).map((element, index) => ({
      id: element.dataset['messageId'],
      index,
      element,
    })),
    complete: true,
    gap: null,
  }
}

export function useOwnMessageKeyboardNavigation({
  isConversationTabActive,
  isMobile,
  scrollRef,
  source,
}: UseOwnMessageKeyboardNavigationOptions) {
  const sourceRef = useRef(source)
  sourceRef.current = source
  const sessionId = source?.sessionId
  const { moveTo, isLastTarget } = useOwnMessageMove(scrollRef, (messageId) => {
    sourceRef.current?.open(messageId)
  })

  useEffect(() => {
    if (isMobile || !isConversationTabActive) return

    let loading = false
    let disposed = false

    // Returns whether the key press is taken.
    const move = (up: boolean, mayLoad: boolean): boolean => {
      const scrollContainer = scrollRef.current
      const source = sourceRef.current
      if (scrollContainer === null) return false
      const target = ownMessageTarget(
        up,
        scrollContainer,
        source?.read() ?? ownMessagesOnPage(scrollContainer),
        isLastTarget,
      )
      if (target === null) return false
      if (target !== undefined) {
        moveTo(target)
        return true
      }
      if (source === undefined || !mayLoad) return false
      loading = true
      const askedAt = source.interruptions.current
      void source.load().then((error) => {
        loading = false
        if (
          disposed ||
          source.interruptions.current !== askedAt ||
          sourceRef.current?.linkOpening === true
        ) {
          return
        }
        // The screen may have moved while waiting, so it is read again.
        if (error === null) move(up, false)
        else source.setError(error)
      })
      return true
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

      if (loading || sourceRef.current?.opening === true) {
        // Ignored, but the browser must not scroll in its place.
        event.preventDefault()
        return
      }
      if (move(event.key === 'ArrowUp', true)) event.preventDefault()
    }

    window.addEventListener('keydown', onKeyDown)
    return () => {
      disposed = true
      window.removeEventListener('keydown', onKeyDown)
    }
  }, [
    isConversationTabActive,
    isLastTarget,
    isMobile,
    moveTo,
    scrollRef,
    sessionId,
  ])
}
