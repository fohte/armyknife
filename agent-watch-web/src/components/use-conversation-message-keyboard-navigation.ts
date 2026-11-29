import { useEffect } from 'react'

import { conversationMessageHighlightDurationMs } from '#components/use-conversation-message-highlight'

type UseOwnMessageKeyboardNavigationOptions = {
  isMobile: boolean
  scrollRef: { current: HTMLDivElement | null }
}

export function useConversationMessageKeyboardNavigation({
  isMobile,
  scrollRef,
}: UseOwnMessageKeyboardNavigationOptions) {
  useEffect(() => {
    if (isMobile) return

    let highlightedMessage: HTMLElement | null = null
    let highlightTimeout: number | undefined

    const clearHighlight = () => {
      if (highlightTimeout !== undefined) {
        window.clearTimeout(highlightTimeout)
        highlightTimeout = undefined
      }
      highlightedMessage?.removeAttribute('data-own-message-highlighted')
      highlightedMessage = null
    }

    const onKeyDown = (event: KeyboardEvent) => {
      if (
        event.defaultPrevented ||
        !event.altKey ||
        event.ctrlKey ||
        event.metaKey ||
        event.shiftKey ||
        (event.key !== 'ArrowUp' && event.key !== 'ArrowDown')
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
      if (scrollContainer === null) return
      const messagesWithActions = new Set(
        Array.from(
          scrollContainer.querySelectorAll<HTMLElement>('[data-message-id]'),
        ).filter(
          (message) =>
            message.dataset['messageId'] !== undefined &&
            message.dataset['messageId'] !== '' &&
            message.querySelector('.message-actions-toolbar button') !== null,
        ),
      )
      const messages = Array.from(
        scrollContainer.querySelectorAll<HTMLElement>(
          '[data-own-message="true"], [data-message-id]',
        ),
      ).filter(
        (message) =>
          message.dataset['ownMessage'] === 'true' ||
          messagesWithActions.has(message),
      )
      if (messages.length === 0) return

      const viewportTop =
        scrollContainer.getBoundingClientRect().top + scrollContainer.clientTop
      const viewportBottom = viewportTop + scrollContainer.clientHeight
      const messageBounds = messages.map((message) =>
        message.getBoundingClientRect(),
      )
      const firstVisibleIndex = messageBounds.findIndex(
        (bounds) => bounds.bottom > viewportTop && bounds.top < viewportBottom,
      )
      const focusedMessage =
        target instanceof Element
          ? messages.find((message) => message.contains(target))
          : undefined
      const focusedIndex =
        focusedMessage === undefined ? -1 : messages.indexOf(focusedMessage)
      const targetIndex =
        focusedIndex !== -1
          ? focusedIndex + (event.key === 'ArrowUp' ? -1 : 1)
          : firstVisibleIndex !== -1
            ? event.key === 'ArrowUp'
              ? firstVisibleIndex - 1
              : firstVisibleIndex + 1
            : event.key === 'ArrowUp'
              ? messageBounds.findLastIndex(
                  (bounds) => bounds.bottom <= viewportTop,
                )
              : messageBounds.findIndex(
                  (bounds) => bounds.top >= viewportBottom,
                )
      const message = messages[targetIndex]
      if (message === undefined) return

      event.preventDefault()
      message.scrollIntoView({ block: 'center', behavior: 'instant' })
      clearHighlight()
      if (message.dataset['ownMessage'] === 'true') {
        message.setAttribute('data-own-message-highlighted', 'true')
        highlightedMessage = message
        highlightTimeout = window.setTimeout(() => {
          if (highlightedMessage !== message) return
          message.removeAttribute('data-own-message-highlighted')
          highlightedMessage = null
          highlightTimeout = undefined
        }, conversationMessageHighlightDurationMs)
      }
      message
        .querySelector<HTMLButtonElement>('.message-actions-toolbar button')
        ?.focus({ preventScroll: true })
    }

    window.addEventListener('keydown', onKeyDown)
    return () => {
      window.removeEventListener('keydown', onKeyDown)
      clearHighlight()
    }
  }, [isMobile, scrollRef])
}
