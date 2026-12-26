import { useEffect, useRef, useState } from 'react'
import { flushSync } from 'react-dom'

import { isConversationAtBottom } from '#components/conversation-scroll-anchor'

// Calls `update` on the first measurement, and as the conversation scrolls or
// changes size.
export function watchConversationPosition(
  scroll: HTMLElement,
  update: () => void,
) {
  if (
    typeof ResizeObserver === 'undefined' ||
    typeof MutationObserver === 'undefined'
  ) {
    return
  }

  // Observing also reports the first position.
  const resizeObserver = new ResizeObserver(update)
  const observe = (node: Node) => {
    if (node instanceof Element) {
      resizeObserver.observe(node, { box: 'border-box' })
    }
  }
  resizeObserver.observe(scroll)
  for (const child of scroll.children) observe(child)
  const mutationObserver = new MutationObserver((records) => {
    for (const record of records) {
      for (const node of record.removedNodes) {
        if (node instanceof Element) resizeObserver.unobserve(node)
      }
      for (const node of record.addedNodes) observe(node)
    }
    update()
  })
  mutationObserver.observe(scroll, { childList: true })
  scroll.addEventListener('scroll', update, { passive: true })

  return () => {
    scroll.removeEventListener('scroll', update)
    mutationObserver.disconnect()
    resizeObserver.disconnect()
  }
}

// Whether the conversation is away from its bottom. Only the caller renders on
// a change.
export function useAwayFromLatest(
  scrollRef: { current: HTMLDivElement | null },
  // Runs on every measurement, changed or not, before the value renders.
  onMeasure?: (away: boolean, scroll: HTMLDivElement) => void,
) {
  const [away, setAway] = useState(false)
  const onMeasureRef = useRef(onMeasure)
  onMeasureRef.current = onMeasure

  // Must stay a passive effect: its observers then run after the ones that keep
  // the conversation at the bottom, which layout effects create.
  useEffect(() => {
    const scroll = scrollRef.current
    if (scroll === null) return
    return watchConversationPosition(scroll, () => {
      const next = !isConversationAtBottom(scroll)
      onMeasureRef.current?.(next, scroll)
      // A later render would let this frame paint a position measured before
      // the conversation moved back to the bottom.
      flushSync(() => {
        setAway(next)
      })
    })
  }, [scrollRef])

  return away
}
