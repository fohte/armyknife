import { useCallback, useEffect, useRef, useState } from 'react'

import { subscribeUserScroll } from '#components/conversation-user-scroll'
import { formatMessageTime } from '#components/message-time'
import { OwnMessageBand } from '#components/own-message-band'
import {
  type OwnMessageEntry,
  type OwnMessageKey,
  ownNeighbor,
} from '#components/own-message-list'
import { OwnMessageLoading } from '#components/own-message-loading'
import {
  isOwnMessageElement,
  ownMessageKeyOf,
  ownMessagesIn,
  type OwnMessageSource,
  type useOwnMessageMove,
} from '#components/use-own-message-move'

type BandMessage = OwnMessageKey & {
  time: string | null
  text: string
}

// What stays in the band after a move from it: `from` until the message moved
// to is on the page, then `to`, read from `element`.
type Pin = {
  from: BandMessage
  to: BandMessage
  element?: HTMLElement
}

function fromEntry({
  id,
  displayIndex,
  queuedPromptId,
  timestamp,
  text,
}: OwnMessageEntry): BandMessage {
  const time = formatMessageTime(timestamp)
  return { id, displayIndex, queuedPromptId, time, text }
}

function fromElement(element: HTMLElement): BandMessage {
  return {
    ...ownMessageKeyOf(element),
    time:
      element.querySelector(':scope > .chat-from > time')?.textContent ?? null,
    text: element.dataset['ownMessageFirstLine'] ?? '',
  }
}

function findPinned(scroll: HTMLElement, { to, element }: Pin) {
  const messages = ownMessagesIn(scroll)
  if (
    element === undefined ||
    to.id !== undefined ||
    to.queuedPromptId !== undefined
  ) {
    return messages.find((message) => isOwnMessageElement(to, message))
  }
  // A message queued from the terminal has nothing that lasts: its position
  // shifts, and it becomes another element with an id once it is read.
  const sameText = (message: HTMLElement) =>
    message.dataset['ownMessageFirstLine'] === to.text
  return messages.includes(element) && sameText(element)
    ? element
    : messages.findLast(sameText)
}

// The last of yours that starts above the bottom edge of the band, while all of
// it is above the screen. A later one under the band counts, so that the band
// of an earlier one never covers the start of its reply.
function findHiddenOwnMessage(
  scroll: HTMLElement,
  source: OwnMessageSource | undefined,
): BandMessage | null {
  const viewportTop = scroll.getBoundingClientRect().top + scroll.clientTop
  const bandBottom =
    viewportTop +
    (Number.parseFloat(
      getComputedStyle(scroll).getPropertyValue('--own-message-band-height'),
    ) || 0)
  const messages = scroll.querySelectorAll<HTMLElement>(
    '[data-own-message="true"]',
  )
  // The messages are in order, so a binary search measures only a few of them.
  let low = 0
  let high = messages.length
  while (low < high) {
    const middle = Math.floor((low + high) / 2)
    const top = messages[middle]?.getBoundingClientRect().top ?? bandBottom
    if (top < bandBottom) low = middle + 1
    else high = middle
  }
  const message = messages[low - 1]
  const gap = scroll.querySelector('.conversation-message-gap')
  // Messages not loaded yet may hold a later one of yours. A gap that starts
  // under the band counts as hidden as a whole.
  if (
    gap !== null &&
    (message === undefined ||
      (message.compareDocumentPosition(gap) &
        Node.DOCUMENT_POSITION_FOLLOWING) !==
        0) &&
    gap.getBoundingClientRect().top < bandBottom
  ) {
    if (source?.complete !== true) return null
    const last = source.prefix.at(-1)
    if (
      last !== undefined &&
      (message === undefined || !isOwnMessageElement(last, message))
    ) {
      return fromEntry(last)
    }
  } else if (message === undefined) {
    // It comes before everything loaded, if anywhere.
    const windowStart = source?.gap?.start
    const last = source?.prefix.findLast(
      (entry) => windowStart === undefined || entry.index < windowStart,
    )
    return last === undefined ? null : fromEntry(last)
  }
  return message === undefined ||
    message.getBoundingClientRect().bottom > viewportTop
    ? null
    : fromElement(message)
}

function useBandMessage(
  scrollRef: { current: HTMLDivElement | null },
  source: OwnMessageSource | undefined,
  subscribeMoves: (listener: () => void) => () => void,
) {
  const [found, setFound] = useState<BandMessage | null>(null)
  const sourceRef = useRef(source)
  sourceRef.current = source
  const pinRef = useRef<Pin | null>(null)
  const updateRef = useRef<() => void>(() => undefined)

  useEffect(() => {
    const scroll = scrollRef.current
    if (
      scroll === null ||
      typeof ResizeObserver === 'undefined' ||
      typeof MutationObserver === 'undefined'
    ) {
      return
    }
    const update = () => {
      let pin = pinRef.current
      if (pin !== null) {
        const element = findPinned(scroll, pin)
        if (element !== undefined) {
          pin.element = element
          pin.to = fromElement(element)
        } else if (pin.element !== undefined && pin.to.id === undefined) {
          // A queued message can be taken back, leaving nothing to stay on.
          pin = pinRef.current = null
        }
      }
      const next =
        pin === null
          ? findHiddenOwnMessage(scroll, sourceRef.current)
          : pin.element !== undefined
            ? pin.to
            : pin.from
      setFound((previous) =>
        previous !== null &&
        next !== null &&
        previous.id === next.id &&
        previous.displayIndex === next.displayIndex &&
        previous.queuedPromptId === next.queuedPromptId &&
        previous.time === next.time &&
        previous.text === next.text
          ? previous
          : next,
      )
    }
    updateRef.current = update
    const unpin = () => {
      if (pinRef.current === null) return
      pinRef.current = null
      update()
    }
    const onUserScroll = () => {
      // The band does not change until the message moved to has opened.
      if (
        pinRef.current?.element === undefined &&
        sourceRef.current?.opening === true
      ) {
        return
      }
      unpin()
    }

    const resizeObserver = new ResizeObserver(update)
    resizeObserver.observe(scroll)
    for (const child of scroll.children) resizeObserver.observe(child)
    const mutationObserver = new MutationObserver((records) => {
      for (const record of records) {
        if (record.target !== scroll) continue
        for (const node of record.removedNodes) {
          if (node instanceof Element) resizeObserver.unobserve(node)
        }
        for (const node of record.addedNodes) {
          if (node instanceof Element) resizeObserver.observe(node)
        }
      }
      update()
    })
    mutationObserver.observe(scroll, {
      childList: true,
      subtree: true,
      characterData: true,
    })
    scroll.addEventListener('scroll', update, { passive: true })
    const unsubscribeUserScroll = subscribeUserScroll(scroll, onUserScroll)
    const unsubscribeMoves = subscribeMoves(unpin)
    update()

    return () => {
      unsubscribeMoves()
      unsubscribeUserScroll()
      scroll.removeEventListener('scroll', update)
      mutationObserver.disconnect()
      resizeObserver.disconnect()
    }
  }, [scrollRef, subscribeMoves])

  // A list that arrives may show the band without a scroll.
  useEffect(() => {
    updateRef.current()
  }, [source?.prefix, source?.latest, source?.complete, source?.gap])

  const pin = useCallback((from: BandMessage, to: BandMessage) => {
    pinRef.current = { from, to }
    updateRef.current()
  }, [])
  const read = useCallback(() => sourceRef.current?.read(), [])

  return { message: found, pin, read }
}

// Holds the state of the band so that scrolling renders nothing else.
export function ConversationOwnMessageBand({
  scrollRef,
  hidden,
  source,
  move,
}: {
  scrollRef: { current: HTMLDivElement | null }
  hidden: boolean
  source?: OwnMessageSource | undefined
  move: ReturnType<typeof useOwnMessageMove>
}) {
  const { message, pin, read } = useBandMessage(
    scrollRef,
    source,
    move.subscribeMoves,
  )
  // Whether a move waits for the list.
  const [waiting, setWaiting] = useState(false)
  const { subscribeWaiting } = move
  useEffect(() => subscribeWaiting(setWaiting), [subscribeWaiting])
  // The key keeps it in place when the band comes or goes.
  const loading =
    waiting || source?.opening === true ? (
      <OwnMessageLoading key="loading" />
    ) : null
  if (hidden || message === null) return loading

  const go = (target: OwnMessageKey, to: BandMessage) => {
    if (move.moveTo(target)) pin(message, to)
  }
  const step = (up: boolean) => {
    if (source?.linkOpening === true) return
    move.request(
      () => {
        const list = read()
        return list === undefined
          ? null
          : ownNeighbor(
              { prefix: [], latest: list.entries, complete: list.complete },
              message,
              up,
            )
      },
      (target) => {
        go(target, fromEntry(target))
      },
    )
  }
  const hasNone = (up: boolean) =>
    source !== undefined && ownNeighbor(source, message, up) === null

  return (
    <>
      <OwnMessageBand
        time={message.time}
        text={message.text}
        previousDisabled={hasNone(true)}
        nextDisabled={hasNone(false)}
        onWheel={(event) => {
          const scroll = scrollRef.current
          // Ctrl with the wheel zooms the page.
          if (scroll === null || event.ctrlKey) return
          // The listeners of the scroll container have to see the wheel too.
          scroll.dispatchEvent(new WheelEvent('wheel', event))
          scroll.scrollBy({ top: event.deltaY })
        }}
        onSelect={() => {
          if (source?.linkOpening !== true) go(message, message)
        }}
        onPrevious={() => {
          step(true)
        }}
        onNext={() => {
          step(false)
        }}
        onFocusLost={() => {
          const scroll = scrollRef.current
          if (scroll === null) return
          // The conversation of the iPhone takes no focus of its own.
          if (!scroll.hasAttribute('tabindex')) scroll.tabIndex = -1
          scroll.focus({ preventScroll: true })
        }}
      />
      {loading}
    </>
  )
}
