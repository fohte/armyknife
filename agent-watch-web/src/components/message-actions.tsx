import '#components/message-actions.css'

import { Button } from '@fohte/ui/button'
import { Copy, Link2 } from 'lucide-react'
import type {
  FocusEvent as ReactFocusEvent,
  PointerEvent as ReactPointerEvent,
  ReactNode,
} from 'react'
import { useEffect, useRef, useState } from 'react'

import { MessageActionsFeedback } from '#components/message-actions-feedback'
import { MobileSheet } from '#components/mobile-sheet'
import { useCopyToClipboard } from '#components/use-copy-to-clipboard'

type MessageActionsProps = {
  children: ReactNode
  text: string
  sessionId?: string | undefined
  messageId?: string | undefined
  isMobile: boolean
  menuOpen?: boolean | undefined
}

function preservesNativeLongPress(target: EventTarget | null): boolean {
  return (
    target instanceof Element &&
    target.closest('a, button, code, pre, [role="button"]') !== null
  )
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
  const [touchMenuOpen, setTouchMenuOpen] = useState(false)
  const [keyboardActionsAvailable, setKeyboardActionsAvailable] =
    useState(false)
  const [preventNativeSelection, setPreventNativeSelection] = useState(false)
  const [lastCopiedAction, setLastCopiedAction] = useState<
    'link' | 'text' | null
  >(null)
  const pointerStart = useRef<{
    pointerId: number
    x: number
    y: number
    timeout: ReturnType<typeof setTimeout>
  } | null>(null)
  const pointerFocusResetTimeout = useRef<number | null>(null)
  const { status: copyStatus, copyText } = useCopyToClipboard()
  const hasLink = sessionId !== undefined && messageId !== undefined
  const hasText = text.trim() !== ''
  const isActionsSheetOpen =
    hasText && (touchMenuOpen || (isMobile && menuOpen))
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
      if (pointerStart.current !== null) {
        clearTimeout(pointerStart.current.timeout)
      }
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

  function clearLongPress(pointerId?: number) {
    const start = pointerStart.current
    if (
      start === null ||
      (pointerId !== undefined && start.pointerId !== pointerId)
    ) {
      return
    }
    clearTimeout(start.timeout)
    pointerStart.current = null
    setPreventNativeSelection(false)
  }

  function handlePointerDown(event: ReactPointerEvent<HTMLDivElement>) {
    if (
      !hasText ||
      event.pointerType !== 'touch' ||
      event.button !== 0 ||
      preservesNativeLongPress(event.target) ||
      (event.target instanceof Element &&
        event.target.closest('[role="dialog"]') !== null)
    ) {
      return
    }
    clearLongPress()
    const pointerId = event.pointerId
    const timeout = setTimeout(() => {
      if (pointerStart.current?.pointerId !== pointerId) return
      pointerStart.current = null
      setTouchMenuOpen(true)
    }, 500)
    pointerStart.current = {
      pointerId,
      x: event.clientX,
      y: event.clientY,
      timeout,
    }
    setPreventNativeSelection(true)
  }

  function handlePointerMove(event: ReactPointerEvent<HTMLDivElement>) {
    const start = pointerStart.current
    if (start === null || start.pointerId !== event.pointerId) return
    if (
      Math.abs(event.clientX - start.x) > 10 ||
      Math.abs(event.clientY - start.y) > 10
    ) {
      clearLongPress(event.pointerId)
    }
  }

  function copyMessageText() {
    setLastCopiedAction('text')
    copyText(text)
    setTouchMenuOpen(false)
    setPreventNativeSelection(false)
  }

  function copyMessageLink() {
    if (sessionId === undefined || messageId === undefined) return
    setLastCopiedAction('link')
    copyText(getMessageLink(sessionId, messageId))
    setTouchMenuOpen(false)
    setPreventNativeSelection(false)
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
      data-menu-open={menuOpen ? 'true' : undefined}
      data-prevent-native-selection={
        preventNativeSelection ? 'true' : undefined
      }
      onContextMenu={(event) => {
        if (
          hasText &&
          !preservesNativeLongPress(event.target) &&
          (isMobile || touchMenuOpen || pointerStart.current !== null)
        ) {
          event.preventDefault()
        }
      }}
      onBlurCapture={handleBlurCapture}
      onFocusCapture={handleFocusCapture}
      onPointerDownCapture={handlePointerDownCapture}
      onPointerCancel={(event) => {
        clearLongPress(event.pointerId)
      }}
      onPointerDown={handlePointerDown}
      onPointerMove={handlePointerMove}
      onPointerUp={(event) => {
        clearLongPress(event.pointerId)
      }}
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
              <Link2 aria-hidden="true" size={13} />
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
      {isActionsSheetOpen ? (
        <MobileSheet
          className="message-actions-sheet"
          label="Message actions"
          portal
          stopPropagation
          onClose={() => {
            setTouchMenuOpen(false)
            setPreventNativeSelection(false)
          }}
        >
          <div
            aria-label="Message actions"
            className="message-actions-menu"
            role="menu"
          >
            <div className="message-actions-preview" role="presentation">
              {text}
            </div>
            {hasLink ? (
              <Button
                type="button"
                variant="plain"
                role="menuitem"
                onClick={copyMessageLink}
              >
                <Link2 aria-hidden="true" size={18} />
                Copy link
              </Button>
            ) : null}
            <Button
              type="button"
              variant="plain"
              role="menuitem"
              onClick={copyMessageText}
            >
              <Copy aria-hidden="true" size={18} />
              Copy text
            </Button>
            <Button
              className="message-actions-cancel"
              role="menuitem"
              type="button"
              variant="plain"
              onClick={() => {
                setTouchMenuOpen(false)
                setPreventNativeSelection(false)
              }}
            >
              Cancel
            </Button>
          </div>
        </MobileSheet>
      ) : null}
    </div>
  )
}
