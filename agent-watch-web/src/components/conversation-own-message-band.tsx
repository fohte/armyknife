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
import { useAwayFromLatest } from '#components/use-away-from-latest'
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

type Band = {
  message: BandMessage | null
  // Where ↑ and ↓ count from.
  origin: OwnMessageKey | null
}

// The own message last moved to, until a scroll. The band stays `before` until
// that message is on the page as `element`.
type Pin = {
  before: Band
  to: OwnMessageKey
  element?: HTMLElement
  text?: string | undefined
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

function findPinned(scroll: HTMLElement, { to, element, text }: Pin) {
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
    message.dataset['ownMessageFirstLine'] === text
  return messages.includes(element) && sameText(element)
    ? element
    : messages.findLast(sameText)
}

// The last of yours starting above the band's bottom edge, if hidden. A later
// one under the band counts, so the band never covers the start of its reply.
function findHiddenOwnMessage(
  scroll: HTMLElement,
  source: OwnMessageSource | undefined,
  moved: boolean,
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
  // Until a scroll after a move, the band covers what is left of the previous
  // message. The extra pixel absorbs scroll rounding.
  const hiddenAbove = moved ? bandBottom + 1 : viewportTop
  return message === undefined ||
    message.getBoundingClientRect().bottom > hiddenAbove
    ? null
    : fromElement(message)
}

const NO_BAND: Band = { message: null, origin: null }

function isSameBand(a: Band, b: Band) {
  return (
    a.message?.id === b.message?.id &&
    a.message?.displayIndex === b.message?.displayIndex &&
    a.message?.queuedPromptId === b.message?.queuedPromptId &&
    a.message?.time === b.message?.time &&
    a.message?.text === b.message?.text &&
    a.origin?.id === b.origin?.id &&
    a.origin?.displayIndex === b.origin?.displayIndex &&
    a.origin?.queuedPromptId === b.origin?.queuedPromptId
  )
}

function useBandMessage(
  scrollRef: { current: HTMLDivElement | null },
  source: OwnMessageSource | undefined,
  subscribeMoves: (listener: (target?: OwnMessageKey) => void) => () => void,
) {
  const [band, setBand] = useState(NO_BAND)
  const bandRef = useRef(band)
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
    const readBand = (): Band => {
      let pin = pinRef.current
      if (pin !== null) {
        const element = findPinned(scroll, pin)
        if (element !== undefined) {
          pin.element = element
          pin.to = ownMessageKeyOf(element)
          pin.text = element.dataset['ownMessageFirstLine']
        } else if (pin.element !== undefined && pin.to.id === undefined) {
          // A queued message can be taken back, leaving nothing to stay on.
          pin = pinRef.current = null
        }
      }
      if (pin !== null && pin.element === undefined) return pin.before
      const message = findHiddenOwnMessage(
        scroll,
        sourceRef.current,
        pin !== null,
      )
      return { message, origin: pin?.to ?? message }
    }
    const update = () => {
      const next = readBand()
      if (isSameBand(bandRef.current, next)) return
      bandRef.current = next
      setBand(next)
    }
    updateRef.current = update
    const onMove = (target?: OwnMessageKey) => {
      if (target === undefined && pinRef.current === null) return
      pinRef.current =
        target === undefined ? null : { before: bandRef.current, to: target }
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
      onMove()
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
    const unsubscribeMoves = subscribeMoves(onMove)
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

  const read = useCallback(() => sourceRef.current?.read(), [])

  return { ...band, read }
}

// Holds the state of the band so that scrolling renders nothing else.
export function ConversationOwnMessageBand({
  scrollRef,
  hidden,
  source,
  move,
  moveDownToLatest,
}: {
  scrollRef: { current: HTMLDivElement | null }
  hidden: boolean
  source?: OwnMessageSource | undefined
  move: ReturnType<typeof useOwnMessageMove>
  moveDownToLatest: () => boolean
}) {
  const { message, origin, read } = useBandMessage(
    scrollRef,
    source,
    move.subscribeMoves,
  )
  const away = useAwayFromLatest(scrollRef)
  const [waitingForList, setWaitingForList] = useState(false)
  const { subscribeWaiting } = move
  useEffect(() => subscribeWaiting(setWaitingForList), [subscribeWaiting])
  // The key keeps it in place when the band comes or goes.
  const loading =
    waitingForList || source?.opening === true ? (
      <OwnMessageLoading key="loading" />
    ) : null
  if (hidden || message === null || origin === null) return loading

  const step = (up: boolean) => {
    if (source?.linkOpening === true) return
    move.request(
      () => {
        const list = read()
        return list === undefined
          ? null
          : ownNeighbor(
              { prefix: [], latest: list.entries, complete: list.complete },
              origin,
              up,
            )
      },
      (target) => {
        move.moveTo(target)
      },
      up ? undefined : moveDownToLatest,
    )
  }

  return (
    <>
      <OwnMessageBand
        time={message.time}
        text={message.text}
        previousDisabled={
          source !== undefined && ownNeighbor(source, origin, true) === null
        }
        // ↓ leads to the latest after your last message.
        nextDisabled={!away}
        onWheel={(event) => {
          const scroll = scrollRef.current
          // Ctrl with the wheel zooms the page.
          if (scroll === null || event.ctrlKey) return
          // The listeners of the scroll container have to see the wheel too.
          scroll.dispatchEvent(new WheelEvent('wheel', event))
          scroll.scrollBy({ top: event.deltaY })
        }}
        onSelect={() => {
          if (source?.linkOpening !== true) move.moveTo(message)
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
