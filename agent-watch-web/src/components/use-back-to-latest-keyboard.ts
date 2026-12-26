import { useEffect } from 'react'

import { isConversationAtBottom } from '#components/conversation-scroll-anchor'

type UseBackToLatestKeyboardOptions = {
  isConversationTabActive: boolean
  isMobile: boolean
  linkedWindow: boolean
  scrollRef: { current: HTMLDivElement | null }
  linkOpening: boolean
  // Whether a move to an own message has not arrived yet.
  isMovePending: () => boolean
  onBackToLatest: () => void
}

export function useBackToLatestKeyboard({
  isConversationTabActive,
  isMobile,
  linkedWindow,
  scrollRef,
  linkOpening,
  isMovePending,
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
        // Not every dialog opened with showModal() has aria-modal.
        document.querySelector('dialog[open], [aria-modal="true"]') !== null
      ) {
        return
      }

      const target = event.target
      if (
        ((target instanceof HTMLInputElement &&
          // These have a value with nothing typed.
          target.type !== 'radio' &&
          target.type !== 'checkbox') ||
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
        (!linkedWindow &&
          isConversationAtBottom(scrollContainer) &&
          // Going to the latest would drop a link that is opening.
          (linkOpening || !isMovePending()))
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
    isMovePending,
    linkOpening,
    linkedWindow,
    onBackToLatest,
    scrollRef,
  ])
}
