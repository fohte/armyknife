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
  // Moves to the latest. Returns false when it does nothing, at the bottom with
  // no move on the way to give up.
  moveDownToLatest: (onTheWay: boolean) => boolean
}

export function useOwnMessageKeyboardNavigation({
  isConversationTabActive,
  isMobile,
  scrollRef,
  source,
  moves,
  moveDownToLatest,
}: UseOwnMessageKeyboardNavigationOptions) {
  const sourceRef = useRef(source)
  sourceRef.current = source
  const sessionId = source?.sessionId

  useEffect(() => {
    if (isMobile || !isConversationTabActive || sessionId === undefined) return

    // A held key dips once when it runs out of messages, not on every repeat.
    let dipped = false
    // Returns whether the key press is taken.
    const move = (up: boolean) =>
      moves.request(
        up,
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
              if (!dipped) moves.bounce()
              dipped = true
              return true
            }
          : // Moving to the latest would drop a link that is opening.
            (onTheWay: boolean) =>
              sourceRef.current?.linkOpening !== true &&
              moveDownToLatest(onTheWay),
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

      if (!event.repeat) dipped = false

      // A held key does not run past what is being moved to.
      if (event.repeat && moves.isPending()) {
        // Ignored, but the browser must not scroll in its place.
        event.preventDefault()
        return
      }
      if (move(event.key === 'ArrowUp')) event.preventDefault()
    }

    window.addEventListener('keydown', onKeyDown)
    return () => {
      window.removeEventListener('keydown', onKeyDown)
      moves.abandon()
      moves.clearHighlight()
    }
  }, [
    isConversationTabActive,
    isMobile,
    moveDownToLatest,
    moves,
    scrollRef,
    sessionId,
  ])
}
