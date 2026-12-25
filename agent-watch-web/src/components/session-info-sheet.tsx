import '#components/session-info-sheet.css'

import { X } from 'lucide-react'
import { type PointerEvent, type ReactNode, useEffect, useRef } from 'react'

import { useOptionalAsyncActionFeedback } from '#async-action-feedback'
import { MobileSheet } from '#components/mobile-sheet'

const SWIPE_CLOSE_DISTANCE = 80
// The sheet hides the composer, so the toasts need not stay clear of it.
const TOAST_BOTTOM_OFFSET = 30

export function SessionInfoSheet({
  title,
  children,
  onClose,
}: {
  title: string
  children: ReactNode
  onClose: () => void
}) {
  const dragStartRef = useRef<{ pointerId: number; y: number } | null>(null)
  const handleRef = useRef<HTMLDivElement>(null)
  const setToastBottomOffset =
    useOptionalAsyncActionFeedback()?.setToastBottomOffset

  useEffect(() => {
    setToastBottomOffset?.(TOAST_BOTTOM_OFFSET)
    return () => {
      setToastBottomOffset?.(null)
    }
  }, [setToastBottomOffset])

  const dragDistance = (event: PointerEvent) => {
    const start = dragStartRef.current
    return start === null || start.pointerId !== event.pointerId
      ? null
      : Math.max(0, event.clientY - start.y)
  }
  const moveSheet = (distance: number) => {
    const sheet = handleRef.current?.parentElement
    if (sheet === null || sheet === undefined) return
    sheet.style.transform =
      distance === 0 ? '' : `translateY(${String(distance)}px)`
  }
  const endDrag = (distance: number | null) => {
    if (distance === null) return
    dragStartRef.current = null
    if (distance >= SWIPE_CLOSE_DISTANCE) onClose()
    else moveSheet(0)
  }

  return (
    <MobileSheet
      label="Session info"
      className="session-info-sheet"
      focusContainer
      onClose={onClose}
    >
      <div
        className="session-info-sheet-handle"
        ref={handleRef}
        onPointerDown={(event) => {
          // A press on the close button stays a click.
          if (
            event.target instanceof Element &&
            event.target.closest('button') !== null
          ) {
            return
          }
          // A second finger must not take over the drag.
          if (dragStartRef.current !== null) return
          dragStartRef.current = {
            pointerId: event.pointerId,
            y: event.clientY,
          }
          event.currentTarget.setPointerCapture(event.pointerId)
        }}
        onPointerMove={(event) => {
          const distance = dragDistance(event)
          if (distance !== null) moveSheet(distance)
        }}
        onPointerUp={(event) => {
          endDrag(dragDistance(event))
        }}
        onPointerCancel={(event) => {
          if (dragStartRef.current?.pointerId !== event.pointerId) return
          dragStartRef.current = null
          moveSheet(0)
        }}
      >
        <span className="session-info-sheet-grabber" aria-hidden="true" />
        <header>
          <h2
            ref={(heading) => {
              // A scroller takes touches from the swipe even with nothing to
              // scroll, so only an overflowing title becomes one.
              heading?.toggleAttribute(
                'data-overflowing',
                heading.scrollHeight > heading.clientHeight,
              )
            }}
          >
            {title}
          </h2>
          <button
            aria-label="Close session info"
            type="button"
            onClick={() => {
              onClose()
            }}
          >
            <X aria-hidden="true" size={20} />
          </button>
        </header>
      </div>
      <div className="session-info-sheet-content">{children}</div>
    </MobileSheet>
  )
}
