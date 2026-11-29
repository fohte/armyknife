import '#components/message-actions.css'

import { Copy, Link } from 'lucide-react'
import type { FocusEvent as ReactFocusEvent, ReactNode } from 'react'
import { useEffect, useRef, useState } from 'react'

import { MessageActionsFeedback } from '#components/message-actions-feedback'
import { useCopyToClipboard } from '#components/use-copy-to-clipboard'

type MessageActionsProps = {
  children: ReactNode
  text: string
  sessionId?: string | undefined
  messageId?: string | undefined
  isMobile: boolean
  menuOpen?: boolean | undefined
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
}: MessageActionsProps) {
  const [keyboardActionsAvailable, setKeyboardActionsAvailable] =
    useState(false)
  const [lastCopiedAction, setLastCopiedAction] = useState<
    'link' | 'text' | null
  >(null)
  const pointerFocusResetTimeout = useRef<number | null>(null)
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

  function handlePointerDownCapture() {
    if (pointerFocusResetTimeout.current !== null) {
      window.clearTimeout(pointerFocusResetTimeout.current)
    }
    pointerFocusResetTimeout.current = window.setTimeout(() => {
      pointerFocusResetTimeout.current = null
    }, 0)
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
      onBlurCapture={handleBlurCapture}
      onFocusCapture={handleFocusCapture}
      onPointerDownCapture={handlePointerDownCapture}
      aria-label={hasText && !isMobile ? 'Conversation message' : undefined}
      data-keyboard-actions-available={
        keyboardActionsAvailable ? 'true' : undefined
      }
      role={hasText && !isMobile ? 'group' : undefined}
    >
      {children}
      {hasText && !isMobile ? (
        <div
          aria-label="Message actions"
          aria-hidden={!menuOpen && !keyboardActionsAvailable}
          className="message-actions-toolbar"
          role="group"
        >
          {hasLink ? (
            <button
              tabIndex={menuOpen || keyboardActionsAvailable ? 0 : -1}
              type="button"
              onClick={copyMessageLink}
            >
              <Link aria-hidden="true" size={13} />
              Copy link
            </button>
          ) : null}
          <button
            aria-label="Copy text"
            title="Copy text"
            tabIndex={menuOpen || keyboardActionsAvailable ? 0 : -1}
            type="button"
            onClick={copyMessageText}
          >
            <Copy aria-hidden="true" size={13} />
          </button>
        </div>
      ) : null}
      {statusMessage === '' ? null : (
        <MessageActionsFeedback message={statusMessage} />
      )}
    </div>
  )
}
