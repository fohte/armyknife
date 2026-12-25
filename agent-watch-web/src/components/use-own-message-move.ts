import { useCallback, useEffect, useMemo, useRef } from 'react'

import {
  isSameOwnMessage,
  type OwnMessageEntry,
  type OwnMessageKey,
  type OwnMessageParts,
  type OwnMessages,
} from '#components/own-message-list'
import { conversationMessageHighlightDurationMs } from '#components/use-conversation-message-highlight'

// How the moves reach the user's own messages, loaded or not.
export type OwnMessageSource = OwnMessageParts & {
  sessionId: string
  // The position of the first message of the latest side.
  head: number
  gap: OwnMessages['gap']
  // The list as it is now, which may be ahead of the parts.
  read: () => OwnMessages
  // Asks for the part of the list before the latest side, and resolves to the
  // message of the error if it fails.
  load: () => Promise<string | null>
  open: (messageId: string) => void
  // Gives up the message being opened.
  cancel: () => void
  opening: boolean
  // A link from outside is opening, and takes the place of a move.
  linkOpening: boolean
  // Changes when what was asked for before is no longer wanted.
  interruptions: { current: number }
  setError: (message: string) => void
}

// The space between messages, kept above the one moved to.
const spaceAboveTargetPx = 14

export function ownMessagesIn(scrollContainer: HTMLElement) {
  return Array.from(
    scrollContainer.querySelectorAll<HTMLElement>('[data-own-message="true"]'),
  )
}

export function ownMessageKeyOf(element: HTMLElement) {
  return {
    id: element.dataset['messageId'],
    displayIndex: Number(element.dataset['conversationIndex']),
    queuedPromptId: element.dataset['queuedPromptId'],
  }
}

export function isOwnMessageElement(
  message: OwnMessageKey,
  element: HTMLElement,
) {
  return isSameOwnMessage(message, ownMessageKeyOf(element))
}

// Moves to own messages, on the page or not. Only the last move asked for
// happens, and it is where the next move starts from.
export function useOwnMessageMove(
  scrollRef: { current: HTMLDivElement | null },
  source: OwnMessageSource | undefined,
) {
  const sourceRef = useRef(source)
  sourceRef.current = source
  // The id, or the element of a message without one.
  const lastTargetRef = useRef<string | HTMLElement | null>(null)
  const highlightRef = useRef<{ message: HTMLElement; timeout: number } | null>(
    null,
  )
  const openingRef = useRef<string | null>(null)
  const moveCountRef = useRef(0)
  // Whether a move waits for the list.
  const waitingRef = useRef(false)
  const waitingListenersRef = useRef(new Set<(waiting: boolean) => void>())
  const listenersRef = useRef(new Set<(target?: OwnMessageKey) => void>())
  const bounceRef = useRef<Animation | null>(null)

  const clearHighlight = useCallback(() => {
    const highlight = highlightRef.current
    if (highlight === null) return
    window.clearTimeout(highlight.timeout)
    highlight.message.removeAttribute('data-own-message-highlighted')
    highlightRef.current = null
  }, [])

  const setWaiting = useCallback((waiting: boolean) => {
    waitingRef.current = waiting
    for (const listener of waitingListenersRef.current) listener(waiting)
  }, [])

  const subscribeWaiting = useCallback(
    (listener: (waiting: boolean) => void) => {
      waitingListenersRef.current.add(listener)
      return () => {
        waitingListenersRef.current.delete(listener)
      }
    },
    [],
  )

  const abandon = useCallback(() => {
    moveCountRef.current += 1
    setWaiting(false)
  }, [setWaiting])

  // Tells the listeners that the conversation has been moved, and to which own
  // message if to one.
  const announceMove = useCallback((target?: OwnMessageKey) => {
    // A move must not be shown shifted by a dip still running.
    bounceRef.current?.cancel()
    for (const listener of listenersRef.current) listener(target)
  }, [])

  // Dips the conversation to show that no own message comes before it.
  const bounce = useCallback(() => {
    bounceRef.current?.cancel()
    if (window.matchMedia('(prefers-reduced-motion: reduce)').matches) return
    // The clip grows with the dip, so nothing shows below the conversation.
    const rest = {
      transform: 'translateY(0px)',
      clipPath: 'inset(0px 0px 0px 0px)',
    }
    bounceRef.current =
      scrollRef.current?.animate(
        [
          { ...rest, easing: 'ease-out' },
          {
            transform: 'translateY(28px)',
            clipPath: 'inset(0px 0px 28px 0px)',
            offset: 120 / 450,
            easing: 'cubic-bezier(0.22, 1, 0.36, 1)',
          },
          rest,
        ],
        450,
      ) ?? null
  }, [scrollRef])

  const subscribeMoves = useCallback(
    (listener: (target?: OwnMessageKey) => void) => {
      listenersRef.current.add(listener)
      return () => {
        listenersRef.current.delete(listener)
      }
    },
    [],
  )

  // Puts an own message at the top of the conversation, clear of the band,
  // which the first of yours has no use for.
  const place = useCallback((message: HTMLElement) => {
    const list = sourceRef.current?.read()
    const first = list?.complete === true ? list.entries[0] : undefined
    const space = `${String(spaceAboveTargetPx)}px`
    message.style.scrollMarginTop =
      first !== undefined && isOwnMessageElement(first, message)
        ? space
        : `calc(var(--own-message-band-height, 0px) + ${space})`
    message.scrollIntoView({ block: 'start', behavior: 'instant' })
    message.style.scrollMarginTop = ''
  }, [])

  // For what takes the conversation from outside, so no move is waited for.
  const giveUp = useCallback(() => {
    abandon()
    announceMove()
  }, [abandon, announceMove])

  // Drops what has not happened yet, for a later move to take its place.
  const replace = useCallback(() => {
    abandon()
    if (sourceRef.current?.opening === true) sourceRef.current.cancel()
  }, [abandon])

  // Returns whether it moves, which it does not to a message already opening.
  const moveTo = useCallback(
    (entry: OwnMessageKey) => {
      const scrollContainer = scrollRef.current
      if (scrollContainer === null) return false
      const source = sourceRef.current
      const message = ownMessagesIn(scrollContainer).find((element) =>
        isOwnMessageElement(entry, element),
      )
      if (message === undefined) {
        if (entry.id === undefined || source === undefined) return false
        if (source.opening && openingRef.current === entry.id) return false
      }
      replace()
      announceMove(entry)
      if (message === undefined) {
        if (entry.id === undefined) return false
        openingRef.current = entry.id
        lastTargetRef.current = entry.id
        source?.open(entry.id)
        return true
      }
      lastTargetRef.current = message.dataset['messageId'] ?? message
      place(message)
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
      return true
    },
    [announceMove, clearHighlight, place, replace, scrollRef],
  )

  // Moves with `go` to what `find` picks, after loading the list when `find`
  // cannot tell, or calls `nowhere` when there is nothing to pick. Returns
  // whether there is something to do.
  const request = useCallback(
    function request(
      find: () => OwnMessageEntry | null | undefined,
      go: (entry: OwnMessageEntry) => void,
      nowhere?: () => void,
      mayLoad = true,
    ): boolean {
      const target = find()
      if (target === null) {
        nowhere?.()
        return nowhere !== undefined
      }
      if (target !== undefined) {
        go(target)
        return true
      }
      const source = sourceRef.current
      if (!mayLoad || source === undefined) return false
      replace()
      const move = moveCountRef.current
      const askedAt = source.interruptions.current
      setWaiting(true)
      void source.load().then((error) => {
        if (moveCountRef.current !== move) return
        setWaiting(false)
        if (
          source.interruptions.current !== askedAt ||
          sourceRef.current?.linkOpening === true
        ) {
          return
        }
        // The screen may have moved while waiting, so it is read again.
        if (error === null) request(find, go, nowhere, false)
        else source.setError(error)
      })
      return true
    },
    [replace, setWaiting],
  )

  const isPending = useCallback(
    () => waitingRef.current || sourceRef.current?.opening === true,
    [],
  )

  const isLastTarget = useCallback((element: HTMLElement) => {
    const lastTarget = lastTargetRef.current
    return typeof lastTarget === 'string'
      ? element.dataset['messageId'] === lastTarget
      : element === lastTarget
  }, [])

  const sessionId = source?.sessionId
  useEffect(
    () => () => {
      abandon()
      announceMove()
      clearHighlight()
    },
    [abandon, announceMove, clearHighlight, sessionId],
  )

  return useMemo(
    () => ({
      moveTo,
      place,
      request,
      abandon,
      isPending,
      isLastTarget,
      clearHighlight,
      bounce,
      announceMove,
      giveUp,
      subscribeMoves,
      subscribeWaiting,
    }),
    [
      moveTo,
      place,
      request,
      abandon,
      isPending,
      isLastTarget,
      clearHighlight,
      bounce,
      announceMove,
      giveUp,
      subscribeMoves,
      subscribeWaiting,
    ],
  )
}
