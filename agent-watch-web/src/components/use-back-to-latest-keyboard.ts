import { useEffect } from 'react'

import { isConversationAtBottom } from '#components/conversation-scroll-anchor'

type UseBackToLatestKeyboardOptions = {
  isConversationTabActive: boolean
  isMobile: boolean
  linkedWindow: boolean
  scrollRef: { current: HTMLDivElement | null }
  onBackToLatest: () => void
}

export function useBackToLatestKeyboard({
  isConversationTabActive,
  isMobile,
  linkedWindow,
  scrollRef,
  onBackToLatest,
}: UseBackToLatestKeyboardOptions) {
  useEffect(() => {
    if (isMobile || !isConversationTabActive) return

    const onKeyDown = (event: KeyboardEvent) => {
      if (
        event.defaultPrevented ||
        event.key !== 'ArrowDown' ||
        !event.metaKey ||
        event.altKey ||
        event.ctrlKey ||
        event.shiftKey ||
        document.querySelector('[aria-modal="true"]') !== null
      ) {
        return
      }

      const target = event.target
      if (
        (target instanceof HTMLInputElement ||
          target instanceof HTMLTextAreaElement) &&
        target.value.length > 0
      ) {
        return
      }
      if (
        target instanceof HTMLElement &&
        target.isContentEditable &&
        target.textContent.length > 0
      ) {
        return
      }

      const scrollContainer = scrollRef.current
      if (
        scrollContainer === null ||
        // The bottom of an older range is not the latest.
        (!linkedWindow && isConversationAtBottom(scrollContainer))
      ) {
        return
      }
      event.preventDefault()
      onBackToLatest()
    }

    window.addEventListener('keydown', onKeyDown)
    return () => {
      window.removeEventListener('keydown', onKeyDown)
    }
  }, [
    isConversationTabActive,
    isMobile,
    linkedWindow,
    onBackToLatest,
    scrollRef,
  ])
}
