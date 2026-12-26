import { useCallback, useEffect, useMemo, useRef } from 'react'

import {
  isSameOwnMessage,
  type OwnMessageEntry,
  type OwnMessageKey,
  type OwnMessageParts,
  type OwnMessages,
  ownNeighbor,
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

// A move up or down, kept while the list cannot tell its target.
type Press = {
  up: boolean
  find: () => OwnMessageEntry | null | undefined
  go: (entry: OwnMessageEntry) => void
  // What a press with nothing to pick does. `onTheWay` says it follows a move
  // that has not arrived. Returns whether the press is taken.
  nowhere?: ((onTheWay: boolean) => boolean) | undefined
}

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
// happens, and it is where the next move starts from. A press up or down made
// on the way counts from where the one before leads.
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
  // The presses waiting for the list, in order, or null when none does.
  const pressesRef = useRef<Press[] | null>(null)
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

  const setPresses = useCallback((presses: Press[] | null) => {
    pressesRef.current = presses
    for (const listener of waitingListenersRef.current) {
      listener(presses !== null)
    }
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
    setPresses(null)
  }, [setPresses])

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
  // which the first of yours has no use for. With only Start of session above
  // it, the conversation goes to its very top to keep that in sight.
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
    const above = message.previousElementSibling
    if (
      message.parentElement !== null &&
      above?.matches('.conversation-session-start') === true
    ) {
      message.parentElement.scrollTop = 0
    }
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

  // The message being opened, which the band and the screen do not show yet.
  const openingMessage = useCallback(
    () =>
      sourceRef.current?.opening === true && openingRef.current !== null
        ? { id: openingRef.current }
        : null,
    [],
  )

  const neighbor = useCallback((message: OwnMessageKey, up: boolean) => {
    const list = sourceRef.current?.read()
    return list === undefined
      ? null
      : ownNeighbor(
          { prefix: [], latest: list.entries, complete: list.complete },
          message,
          up,
        )
  }, [])

  // Moves with `go` one message up or down, from the one being opened or else
  // as `find` picks, after loading the list when that cannot be told. Calls
  // `nowhere` when there is nothing to pick, except for a move up that follows
  // one not arrived yet. Returns whether the press is taken.
  const request = useCallback(
    (
      up: boolean,
      find: Press['find'],
      go: Press['go'],
      nowhere?: Press['nowhere'],
    ): boolean => {
      const press = { up, find, go, nowhere }
      if (pressesRef.current !== null) {
        pressesRef.current.push(press)
        return true
      }
      const opening = openingMessage()
      const target = opening === null ? find() : neighbor(opening, up)
      if (target === null) {
        if (up && opening !== null) return true
        return nowhere?.(opening !== null) ?? false
      }
      if (target !== undefined) {
        go(target)
        return true
      }
      const source = sourceRef.current
      if (source === undefined) return false
      replace()
      const move = moveCountRef.current
      const askedAt = source.interruptions.current
      const presses = [press]
      setPresses(presses)
      void source.load().then((error) => {
        if (moveCountRef.current !== move) return
        setPresses(null)
        if (
          source.interruptions.current !== askedAt ||
          sourceRef.current?.linkOpening === true
        ) {
          return
        }
        if (error !== null) {
          source.setError(error)
          return
        }
        // The screen may have moved while waiting, so it is read again. Past
        // your last message is the latest, and before your first is nothing.
        let from: OwnMessageKey | 'latest' | null = opening
        let arrive: (() => void) | null = null
        for (const press of presses) {
          let entry: OwnMessageEntry | null | undefined
          if (from === 'latest') {
            // Read from the source as it is now, not as it was when asked.
            entry = press.up ? sourceRef.current?.read().entries.at(-1) : null
          } else {
            entry = from === null ? press.find() : neighbor(from, press.up)
          }
          if (entry === null && !press.up) {
            // A further press down stays at the latest.
            if (from !== 'latest') {
              // With no move before it, the bottom is left as it is.
              const onTheWay = from !== null
              arrive = () => press.nowhere?.(onTheWay)
            }
            from = 'latest'
          } else if (entry !== null && entry !== undefined) {
            const target = entry
            from = target
            arrive = () => {
              press.go(target)
            }
          }
        }
        if (arrive !== null) arrive()
        // The opening given up above is taken up again.
        else if (opening !== null) moveTo(opening)
        // No press led anywhere, so the first one answers for them all.
        else if (find() === null) nowhere?.(false)
      })
      return true
    },
    [moveTo, neighbor, openingMessage, replace, setPresses],
  )

  const isPending = useCallback(
    () => pressesRef.current !== null || sourceRef.current?.opening === true,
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
      openingMessage,
      neighbor,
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
      openingMessage,
      neighbor,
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
