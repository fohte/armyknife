import '#components/message-actions.css'

import { Button } from '@fohte/ui/button'
import { Copy, Link2 } from 'lucide-react'
import type { PointerEvent as ReactPointerEvent, ReactNode } from 'react'
import { useEffect, useRef, useState } from 'react'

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
  const [desktopHover, setDesktopHover] = useState(false)
  const [desktopFocus, setDesktopFocus] = useState(false)
  const [lastCopiedAction, setLastCopiedAction] = useState<
    'link' | 'text' | null
  >(null)
  const pointerStart = useRef<{
    pointerId: number
    x: number
    y: number
    timeout: ReturnType<typeof setTimeout>
  } | null>(null)
  const copyText = useCopyToClipboard(text)
  const copyLink = useCopyToClipboard(
    sessionId === undefined || messageId === undefined
      ? ''
      : getMessageLink(sessionId, messageId),
  )
  const hasLink = sessionId !== undefined && messageId !== undefined
  const hasText = text.trim() !== ''
  const isPhoneMenuOpen = hasText && isMobile && (menuOpen || touchMenuOpen)
  const isDesktopMenuOpen =
    hasText && !isMobile && (menuOpen || desktopHover || desktopFocus)
  const lastCopiedStatus =
    lastCopiedAction === 'link'
      ? copyLink.status
      : lastCopiedAction === 'text'
        ? copyText.status
        : 'idle'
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
    },
    [],
  )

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
  }

  function handlePointerDown(event: ReactPointerEvent<HTMLDivElement>) {
    if (
      !isMobile ||
      !hasText ||
      event.pointerType !== 'touch' ||
      event.button !== 0 ||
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
    copyText.copy()
    setTouchMenuOpen(false)
  }

  function copyMessageLink() {
    setLastCopiedAction('link')
    copyLink.copy()
    setTouchMenuOpen(false)
  }

  return (
    <div
      className="message-actions"
      data-menu-open={menuOpen ? 'true' : undefined}
      onContextMenu={(event) => {
        if (isMobile && hasText) event.preventDefault()
      }}
      onFocusCapture={() => {
        if (!isMobile) setDesktopFocus(true)
      }}
      onBlurCapture={(event) => {
        if (
          !isMobile &&
          !(
            event.relatedTarget instanceof Node &&
            event.currentTarget.contains(event.relatedTarget)
          )
        ) {
          setDesktopFocus(false)
        }
      }}
      onPointerCancel={(event) => {
        clearLongPress(event.pointerId)
      }}
      onPointerDown={handlePointerDown}
      onPointerEnter={(event) => {
        if (!isMobile && event.pointerType === 'mouse') setDesktopHover(true)
      }}
      onPointerLeave={() => {
        setDesktopHover(false)
      }}
      onPointerMove={handlePointerMove}
      onPointerUp={(event) => {
        clearLongPress(event.pointerId)
      }}
    >
      {children}
      {isDesktopMenuOpen && statusMessage === '' ? (
        <div
          aria-label="Message actions"
          className="message-actions-toolbar"
          role="group"
        >
          {hasLink ? (
            <button type="button" onClick={copyMessageLink}>
              <Link2 aria-hidden="true" size={13} />
              Copy link
            </button>
          ) : null}
          <button
            aria-label="Copy text"
            title="Copy text"
            type="button"
            onClick={copyMessageText}
          >
            <Copy aria-hidden="true" size={13} />
          </button>
        </div>
      ) : null}
      {statusMessage === '' ? null : (
        <span className="message-actions-feedback" role="status">
          {statusMessage}
        </span>
      )}
      {isPhoneMenuOpen ? (
        <MobileSheet
          className="message-actions-sheet"
          label="Message actions"
          onClose={() => {
            setTouchMenuOpen(false)
          }}
        >
          <div
            aria-label="Message actions"
            className="message-actions-menu"
            role="menu"
          >
            <div className="message-actions-preview">{text}</div>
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
              type="button"
              variant="plain"
              onClick={() => {
                setTouchMenuOpen(false)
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
