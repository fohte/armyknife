import { useEffect } from 'react'

type UseConversationMessageKeyboardNavigationOptions = {
  isConversationTabActive?: boolean
  isMobile: boolean
  scrollRef: { current: HTMLDivElement | null }
}

export function useConversationMessageKeyboardNavigation({
  isConversationTabActive = true,
  isMobile,
  scrollRef,
}: UseConversationMessageKeyboardNavigationOptions) {
  useEffect(() => {
    if (isMobile || !isConversationTabActive) return

    const onKeyDown = (event: KeyboardEvent) => {
      if (
        event.defaultPrevented ||
        event.altKey ||
        event.ctrlKey ||
        event.metaKey ||
        event.shiftKey ||
        (event.key !== 'ArrowUp' && event.key !== 'ArrowDown')
      ) {
        return
      }

      const scrollContainer = scrollRef.current
      if (scrollContainer === null) return
      const target = event.target
      const isKeyboardFocusedTarget =
        target instanceof HTMLElement && target.matches(':focus-visible')
      const isConversationStop =
        target === scrollContainer && isKeyboardFocusedTarget
      const isMessageAction =
        isKeyboardFocusedTarget &&
        target instanceof Element &&
        target.closest('.message-actions-toolbar') !== null
      if (!isConversationStop && !isMessageAction) return

      const messages = Array.from(
        scrollContainer.querySelectorAll<HTMLElement>(
          '.chat-user-group, .chat-assistant-message',
        ),
      ).filter(
        (message) =>
          message.querySelector('.message-actions-toolbar button') !== null,
      )
      if (messages.length === 0) return

      const currentMessage =
        target instanceof Element
          ? messages.find((message) => message.contains(target))
          : undefined
      const currentIndex =
        currentMessage === undefined ? -1 : messages.indexOf(currentMessage)
      let targetIndex = currentIndex + (event.key === 'ArrowUp' ? -1 : 1)

      if (currentIndex === -1) {
        const viewportTop =
          scrollContainer.getBoundingClientRect().top +
          scrollContainer.clientTop
        const viewportBottom = viewportTop + scrollContainer.clientHeight
        const visibleIndices = messages.flatMap((message, index) => {
          const bounds = message.getBoundingClientRect()
          return bounds.bottom > viewportTop && bounds.top < viewportBottom
            ? [index]
            : []
        })
        const firstVisibleIndex = visibleIndices[0]
        const lastVisibleIndex = visibleIndices.at(-1)
        targetIndex =
          event.key === 'ArrowDown'
            ? (firstVisibleIndex ?? 0)
            : (lastVisibleIndex ?? messages.length - 1)
      }

      const message = messages[targetIndex]
      if (message === undefined) return
      const action = message.querySelector<HTMLButtonElement>(
        '.message-actions-toolbar button',
      )
      if (action === null) return

      event.preventDefault()
      message.scrollIntoView({ block: 'center', behavior: 'instant' })
      action.focus({ preventScroll: true })
    }

    window.addEventListener('keydown', onKeyDown)
    return () => {
      window.removeEventListener('keydown', onKeyDown)
    }
  }, [isConversationTabActive, isMobile, scrollRef])
}
