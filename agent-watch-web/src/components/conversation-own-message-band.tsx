import { useCallback, useEffect, useRef, useState } from 'react'

import { formatMessageTime } from '#components/message-time'
import { OwnMessageBand } from '#components/own-message-band'
import {
  isSameOwnMessage,
  type OwnMessageEntry,
  type OwnMessageKey,
  ownNeighbor,
} from '#components/own-message-list'
import {
  isOwnMessageElement,
  ownMessagesIn,
  type OwnMessageSource,
  type useOwnMessageMove,
} from '#components/use-own-message-move'

type BandMessage = OwnMessageKey & {
  time: string | null
  text: string
}

// What stays in the band after a move from it: `from` until the message moved
// to is on the page, then `to`.
type Pin = { from: BandMessage; to: BandMessage; arrived: boolean }

const SCROLL_KEYS = [
  'ArrowDown',
  'ArrowUp',
  'End',
  'Home',
  'PageDown',
  'PageUp',
  ' ',
]

function fromEntry({
  id,
  displayIndex,
  timestamp,
  text,
}: OwnMessageEntry): BandMessage {
  return { id, displayIndex, time: formatMessageTime(timestamp), text }
}

function fromElement(element: HTMLElement): BandMessage {
  return {
    id: element.dataset['messageId'],
    displayIndex: Number(element.dataset['conversationIndex']),
    time:
      element.querySelector(':scope > .chat-from > time')?.textContent ?? null,
    text: element.dataset['ownMessageFirstLine'] ?? '',
  }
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
      const pin = pinRef.current
      if (pin !== null) {
        pin.arrived ||= ownMessagesIn(scroll).some((element) =>
          isOwnMessageElement(pin.to, element),
        )
      }
      const next =
        pin === null
          ? findHiddenOwnMessage(scroll, sourceRef.current)
          : pin.arrived
            ? pin.to
            : pin.from
      setFound((previous) =>
        previous !== null &&
        next !== null &&
        isSameOwnMessage(previous, next) &&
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
    // The scrolls of the user, not those made to move or to keep the place.
    const onUserScroll = () => {
      // The band does not change until the message moved to has opened.
      if (
        pinRef.current?.arrived === false &&
        sourceRef.current?.opening === true
      ) {
        return
      }
      unpin()
    }
    const onWheel = (event: WheelEvent) => {
      if (!event.ctrlKey) onUserScroll()
    }
    const onKeyDown = (event: KeyboardEvent) => {
      if (
        event.altKey ||
        event.ctrlKey ||
        event.metaKey ||
        !SCROLL_KEYS.includes(event.key) ||
        (event.target instanceof Element &&
          event.target.closest(
            event.key === ' '
              ? 'input, textarea, select, button, summary, [contenteditable]'
              : 'input, textarea, select, [contenteditable]',
          ) !== null)
      ) {
        return
      }
      onUserScroll()
    }
    // A press on the scrollbar.
    const onPointerDown = (event: PointerEvent) => {
      if (event.target === scroll && event.offsetX >= scroll.clientWidth) {
        onUserScroll()
      }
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
    scroll.addEventListener('wheel', onWheel, { passive: true })
    scroll.addEventListener('touchmove', onUserScroll, { passive: true })
    scroll.addEventListener('keydown', onKeyDown)
    scroll.addEventListener('pointerdown', onPointerDown)
    const unsubscribe = subscribeMoves(unpin)
    update()

    return () => {
      unsubscribe()
      scroll.removeEventListener('scroll', update)
      scroll.removeEventListener('wheel', onWheel)
      scroll.removeEventListener('touchmove', onUserScroll)
      scroll.removeEventListener('keydown', onKeyDown)
      scroll.removeEventListener('pointerdown', onPointerDown)
      mutationObserver.disconnect()
      resizeObserver.disconnect()
    }
  }, [scrollRef, subscribeMoves])

  // A list that arrives may show the band without a scroll.
  useEffect(() => {
    updateRef.current()
  }, [source?.prefix, source?.latest, source?.complete, source?.gap])

  const pin = useCallback((from: BandMessage, to: BandMessage) => {
    pinRef.current = { from, to, arrived: false }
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
  if (hidden || message === null) return null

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
  )
}
