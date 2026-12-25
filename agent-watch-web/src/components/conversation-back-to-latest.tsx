import { useEffect, useRef, useState } from 'react'
import { flushSync } from 'react-dom'

import { BackToLatestButton } from '#components/back-to-latest-button'
import { isConversationAtBottom } from '#components/conversation-scroll-anchor'

// Holds the state of the button so that scrolling renders nothing else.
export function ConversationBackToLatest({
  scrollRef,
  onClick,
  isMobile,
}: {
  scrollRef: { current: HTMLDivElement | null }
  onClick: () => void
  isMobile: boolean
}) {
  const [shown, setShown] = useState(false)
  const buttonRef = useRef<HTMLButtonElement>(null)

  // Must stay a passive effect: its observers then run after the ones that keep
  // the conversation at the bottom, which layout effects create.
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
      const away = !isConversationAtBottom(scroll)
      const button = buttonRef.current
      if (!away && button !== null && document.activeElement === button) {
        // The conversation of the iPhone takes no focus of its own.
        if (!scroll.hasAttribute('tabindex')) scroll.tabIndex = -1
        scroll.focus({ preventScroll: true })
      }
      // A later render would let this frame paint a position measured before
      // the conversation moved back to the bottom.
      flushSync(() => {
        setShown(away)
      })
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
  }, [scrollRef])

  return shown ? (
    <BackToLatestButton ref={buttonRef} isMobile={isMobile} onClick={onClick} />
  ) : null
}
