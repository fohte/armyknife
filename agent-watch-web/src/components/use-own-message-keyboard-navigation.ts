import { useEffect, useRef } from 'react'

import { ownMessageTarget } from '#components/own-message-target'
import type {
  OwnMessageSource,
  useOwnMessageMove,
} from '#components/use-own-message-move'

type UseOwnMessageKeyboardNavigationOptions = {
  isConversationTabActive: boolean
  isMobile: boolean
  scrollRef: { current: HTMLDivElement | null }
  source?: OwnMessageSource | undefined
  moves: ReturnType<typeof useOwnMessageMove>
}

export function useOwnMessageKeyboardNavigation({
  isConversationTabActive,
  isMobile,
  scrollRef,
  source,
  moves,
}: UseOwnMessageKeyboardNavigationOptions) {
  const sourceRef = useRef(source)
  sourceRef.current = source
  const sessionId = source?.sessionId

  useEffect(() => {
    if (isMobile || !isConversationTabActive || sessionId === undefined) return

    // Returns whether the key press is taken.
    const move = (up: boolean, repeat: boolean) =>
      moves.request(
        () => {
          const scrollContainer = scrollRef.current
          const source = sourceRef.current
          return scrollContainer === null || source === undefined
            ? null
            : ownMessageTarget(
                up,
                scrollContainer,
                source.read(),
                moves.isLastTarget,
              )
        },
        (target) => {
          moves.moveTo(target)
        },
        up
          ? () => {
              // A held key must not start the dip over and over.
              if (!repeat) moves.bounce()
            }
          : undefined,
      )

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

      if (moves.isPending()) {
        // Ignored, but the browser must not scroll in its place.
        event.preventDefault()
        return
      }
      if (move(event.key === 'ArrowUp', event.repeat)) event.preventDefault()
    }

    window.addEventListener('keydown', onKeyDown)
    return () => {
      window.removeEventListener('keydown', onKeyDown)
      moves.abandon()
      moves.clearHighlight()
    }
  }, [isConversationTabActive, isMobile, moves, scrollRef, sessionId])
}
