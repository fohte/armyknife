import { useEffect, useState } from 'react'

import { OwnMessageBand } from '#components/own-message-band'

type BandMessage = {
  element: HTMLElement
  time: string | null
  text: string
}

// The last of yours that starts above the bottom edge of the band, while all of
// it is above the screen. A later one under the band counts, so that the band
// of an earlier one never covers the start of its reply.
function findHiddenOwnMessage(scroll: HTMLElement): HTMLElement | null {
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
  if (
    message === undefined ||
    message.getBoundingClientRect().bottom > viewportTop
  ) {
    return null
  }
  // Messages not loaded yet may hold a later one of yours.
  const gap = scroll.querySelector('.conversation-message-gap')
  return gap !== null &&
    (message.compareDocumentPosition(gap) &
      Node.DOCUMENT_POSITION_FOLLOWING) !==
      0 &&
    gap.getBoundingClientRect().top < bandBottom
    ? null
    : message
}

function useHiddenOwnMessage(scrollRef: {
  current: HTMLDivElement | null
}): BandMessage | null {
  const [found, setFound] = useState<BandMessage | null>(null)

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
      const element = findHiddenOwnMessage(scroll)
      const next =
        element === null
          ? null
          : {
              element,
              time:
                element.querySelector(':scope > .chat-from > time')
                  ?.textContent ?? null,
              text: element.dataset['ownMessageFirstLine'] ?? '',
            }
      setFound((previous) =>
        previous?.element === next?.element &&
        previous?.time === next?.time &&
        previous?.text === next?.text
          ? previous
          : next,
      )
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
    update()

    return () => {
      scroll.removeEventListener('scroll', update)
      mutationObserver.disconnect()
      resizeObserver.disconnect()
    }
  }, [scrollRef])

  return found
}

// Holds the state of the band so that scrolling renders nothing else.
export function ConversationOwnMessageBand({
  scrollRef,
  hidden,
}: {
  scrollRef: { current: HTMLDivElement | null }
  hidden: boolean
}) {
  const message = useHiddenOwnMessage(scrollRef)
  if (hidden || message === null) return null

  return (
    <OwnMessageBand
      time={message.time}
      text={message.text}
      onWheel={(event) => {
        const scroll = scrollRef.current
        // Ctrl with the wheel zooms the page.
        if (scroll === null || event.ctrlKey) return
        // The listeners of the scroll container have to see the wheel too.
        scroll.dispatchEvent(new WheelEvent('wheel', event))
        scroll.scrollBy({ top: event.deltaY })
      }}
      onSelect={() => {
        message.element.scrollIntoView({
          block: 'center',
          behavior: 'instant',
        })
        // The band may go away with its button, which would drop the focus.
        scrollRef.current?.focus({ preventScroll: true })
      }}
    />
  )
}
