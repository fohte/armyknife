import '#components/message-actions.css'

import { Button } from '@fohte/ui/button'
import { Copy, Link2 } from 'lucide-react'
import type { PointerEvent as ReactPointerEvent, ReactNode } from 'react'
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
  const [desktopActionsReady, setDesktopActionsReady] = useState(false)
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
  const isActionsSheetOpen =
    hasText && (touchMenuOpen || (isMobile && menuOpen))
  const showDesktopActions =
    hasText && !isMobile && (menuOpen || desktopActionsReady)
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

  useEffect(() => {
    setDesktopActionsReady(true)
  }, [])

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
        if (
          hasText &&
          (isMobile || touchMenuOpen || pointerStart.current !== null)
        ) {
          event.preventDefault()
        }
      }}
      onPointerCancel={(event) => {
        clearLongPress(event.pointerId)
      }}
      onPointerDown={handlePointerDown}
      onPointerMove={handlePointerMove}
      onPointerUp={(event) => {
        clearLongPress(event.pointerId)
      }}
    >
      {children}
      {showDesktopActions && statusMessage === '' ? (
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
        <MessageActionsFeedback message={statusMessage} />
      )}
      {isActionsSheetOpen ? (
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
