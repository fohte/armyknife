import '#components/message-actions.css'

import { Copy, Link } from 'lucide-react'
import type {
  FocusEvent as ReactFocusEvent,
  MouseEvent as ReactMouseEvent,
  PointerEvent as ReactPointerEvent,
  ReactNode,
} from 'react'
import { useEffect, useRef, useState } from 'react'

import { MessageActionsFeedback } from '#components/message-actions-feedback'
import { useCopyToClipboard } from '#components/use-copy-to-clipboard'
import { isKeyboardDismissTap } from '#components/use-keyboard-dismiss'

type MessageActionsProps = {
  children: ReactNode
  text: string
  sessionId?: string | undefined
  messageId?: string | undefined
  isMobile: boolean
  menuOpen?: boolean | undefined
  messageActionsIndex?: number | undefined
  onMobileMessageTap?: (index: number | null) => void
}

function getMessageLink(sessionId: string, messageId: string): string {
  const params = new URLSearchParams([
    ['session', sessionId],
    ['message', messageId],
  ])
  return `${window.location.origin}${window.location.pathname}?${params.toString()}`
}

export function MessageActions({
  children,
  text,
  sessionId,
  messageId,
  isMobile,
  menuOpen = false,
  messageActionsIndex,
  onMobileMessageTap,
}: MessageActionsProps) {
  const [keyboardActionsAvailable, setKeyboardActionsAvailable] =
    useState(false)
  const [lastCopiedAction, setLastCopiedAction] = useState<
    'link' | 'text' | null
  >(null)
  const pointerFocusResetTimeout = useRef<number | null>(null)
  const selectedAtPointerDown = useRef(false)
  const menuOpenAtPointerDown = useRef(false)
  const { status: copyStatus, copyText } = useCopyToClipboard()
  const hasLink = sessionId !== undefined && messageId !== undefined
  const hasText = text.trim() !== ''
  const lastCopiedStatus = lastCopiedAction === null ? 'idle' : copyStatus
  const copiedActionLabel = lastCopiedAction === 'link' ? 'link' : 'text'
  const statusMessage =
    lastCopiedStatus === 'idle'
      ? ''
      : lastCopiedStatus === 'copied'
        ? `Message ${copiedActionLabel} copied`
        : `Could not copy message ${copiedActionLabel}`

  useEffect(
    () => () => {
      if (pointerFocusResetTimeout.current !== null) {
        window.clearTimeout(pointerFocusResetTimeout.current)
      }
    },
    [],
  )

  function handlePointerDownCapture(event: ReactPointerEvent<HTMLDivElement>) {
    const target = event.target
    selectedAtPointerDown.current = window.getSelection()?.isCollapsed === false
    menuOpenAtPointerDown.current =
      menuOpen &&
      target instanceof Element &&
      target.closest('.message-actions-toolbar') === null
    if (pointerFocusResetTimeout.current !== null) {
      window.clearTimeout(pointerFocusResetTimeout.current)
    }
    pointerFocusResetTimeout.current = window.setTimeout(() => {
      pointerFocusResetTimeout.current = null
    }, 0)
  }

  function handleMobileMessageClick(event: ReactMouseEvent<HTMLDivElement>) {
    if (!isMobile || messageActionsIndex === undefined) return
    const target = event.target
    if (
      target instanceof Element &&
      target.closest('.message-actions-toolbar') !== null
    ) {
      selectedAtPointerDown.current = false
      menuOpenAtPointerDown.current = false
      return
    }
    if (
      selectedAtPointerDown.current ||
      window.getSelection()?.isCollapsed === false
    ) {
      event.preventDefault()
      window.getSelection()?.removeAllRanges()
      onMobileMessageTap?.(null)
    } else if (menuOpenAtPointerDown.current) {
      onMobileMessageTap?.(null)
    } else if (
      target instanceof Element &&
      target.closest(
        'a, button, input, textarea, select, summary, label, [role="button"], [role="link"], [role="menuitem"], [role="option"], [role="checkbox"], [role="radio"], [role="switch"], [role="tab"], [contenteditable="true"], [tabindex]:not([tabindex="-1"])',
      ) !== null
    ) {
      selectedAtPointerDown.current = false
      menuOpenAtPointerDown.current = false
      return
    } else if (!isKeyboardDismissTap(event.nativeEvent)) {
      onMobileMessageTap?.(messageActionsIndex)
    }
    selectedAtPointerDown.current = false
    menuOpenAtPointerDown.current = false
  }

  function copyMessageText() {
    setLastCopiedAction('text')
    copyText(text)
  }

  function copyMessageLink() {
    if (sessionId === undefined || messageId === undefined) return
    setLastCopiedAction('link')
    copyText(getMessageLink(sessionId, messageId))
  }

  function handleBlurCapture(event: ReactFocusEvent<HTMLDivElement>) {
    if (
      event.relatedTarget instanceof Node &&
      event.currentTarget.contains(event.relatedTarget)
    ) {
      return
    }
    setKeyboardActionsAvailable(false)
  }

  function handleFocusCapture(event: ReactFocusEvent<HTMLDivElement>) {
    const focusIsInToolbar =
      event.target instanceof Element &&
      event.target.closest('.message-actions-toolbar') !== null
    if (
      !(event.target instanceof Node) ||
      !event.currentTarget.contains(event.target) ||
      (pointerFocusResetTimeout.current !== null && !focusIsInToolbar)
    ) {
      return
    }
    setKeyboardActionsAvailable(true)
  }

  return (
    <div
      className="message-actions"
      data-mobile={isMobile ? 'true' : undefined}
      data-menu-open={menuOpen ? 'true' : undefined}
      data-message-actions-index={messageActionsIndex}
      onBlurCapture={handleBlurCapture}
      onFocusCapture={handleFocusCapture}
      onPointerDownCapture={handlePointerDownCapture}
      onClick={handleMobileMessageClick}
      aria-label={hasText && !isMobile ? 'Conversation message' : undefined}
      data-keyboard-actions-available={
        keyboardActionsAvailable ? 'true' : undefined
      }
      role={hasText && !isMobile ? 'group' : undefined}
    >
      {children}
      {(isMobile ? hasText || hasLink : hasText) ? (
        <div
          aria-label="Message actions"
          aria-hidden={
            isMobile ? !menuOpen : !menuOpen && !keyboardActionsAvailable
          }
          className="message-actions-toolbar"
          role="group"
        >
          {hasLink ? (
            <button
              tabIndex={
                menuOpen || (!isMobile && keyboardActionsAvailable) ? 0 : -1
              }
              type="button"
              onClick={copyMessageLink}
            >
              <Link aria-hidden="true" size={isMobile ? 16 : 13} />
              <span>Copy link</span>
            </button>
          ) : null}
          {hasText ? (
            <button
              aria-label="Copy text"
              title="Copy text"
              tabIndex={
                menuOpen || (!isMobile && keyboardActionsAvailable) ? 0 : -1
              }
              type="button"
              onClick={copyMessageText}
            >
              <Copy aria-hidden="true" size={isMobile ? 16 : 13} />
              {isMobile ? <span>Copy text</span> : null}
            </button>
          ) : null}
        </div>
      ) : null}
      {statusMessage === '' ? null : (
        <MessageActionsFeedback message={statusMessage} />
      )}
    </div>
  )
}
