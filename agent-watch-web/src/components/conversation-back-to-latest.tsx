import { useRef } from 'react'

import { BackToLatestButton } from '#components/back-to-latest-button'
import { useAwayFromLatest } from '#components/use-away-from-latest'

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
  const buttonRef = useRef<HTMLButtonElement>(null)
  const shown = useAwayFromLatest(scrollRef, (away, scroll) => {
    const button = buttonRef.current
    if (!away && button !== null && document.activeElement === button) {
      // The conversation of the iPhone takes no focus of its own.
      if (!scroll.hasAttribute('tabindex')) scroll.tabIndex = -1
      scroll.focus({ preventScroll: true })
    }
  })

  return shown ? (
    <BackToLatestButton ref={buttonRef} isMobile={isMobile} onClick={onClick} />
  ) : null
}
