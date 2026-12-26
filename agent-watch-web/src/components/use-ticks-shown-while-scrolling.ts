import { useCallback, useEffect, useRef, useState } from 'react'

import { isConversationAtBottom } from '#components/conversation-scroll-anchor'
import { subscribeUserScroll } from '#components/conversation-user-scroll'

// How long after an input a scroll is taken as the user's, and how long the
// ticks stay after the last one.
const LINGER_MS = 1000

// Tells whether the ticks of the phone show: from a scroll of the user until
// shortly after the conversation stops. `hold` keeps them and stops the
// conversation while a finger is on them.
export function useTicksShownWhileScrolling(
  scrollRef: { current: HTMLDivElement | null },
  enabled: boolean,
) {
  const [shown, setShown] = useState(false)
  const holdRef = useRef<(held: boolean) => void>(() => undefined)

  useEffect(() => {
    const scroll = scrollRef.current
    if (!enabled || scroll === null) return
    let userScrolledAt = -Infinity
    let visible = false
    let held = false
    let timeout: number | undefined
    const hideLater = () => {
      window.clearTimeout(timeout)
      timeout = window.setTimeout(() => {
        visible = false
        setShown(false)
      }, LINGER_MS)
    }
    // Momentum scrolls with no input, so the scrolls keep the ticks once shown.
    const onScroll = () => {
      // Following the latest scrolls at the bottom for as long as a reply runs.
      if (held || isConversationAtBottom(scroll)) return
      if (!visible && Date.now() - userScrolledAt > LINGER_MS) return
      visible = true
      setShown(true)
      hideLater()
    }
    const unsubscribe = subscribeUserScroll(scroll, () => {
      userScrolledAt = Date.now()
    })
    scroll.addEventListener('scroll', onScroll, { passive: true })
    holdRef.current = (next) => {
      if (next === held) return
      held = next
      // Also stops a momentum scroll, which would undo a move.
      scroll.style.overflow = next ? 'hidden' : ''
      if (next) window.clearTimeout(timeout)
      else hideLater()
    }
    return () => {
      holdRef.current(false)
      holdRef.current = () => undefined
      window.clearTimeout(timeout)
      unsubscribe()
      scroll.removeEventListener('scroll', onScroll)
      setShown(false)
    }
  }, [scrollRef, enabled])

  const hold = useCallback((held: boolean) => {
    holdRef.current(held)
  }, [])

  return { shown, hold }
}
