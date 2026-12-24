import { Button } from '@fohte/ui/button'
import { Clock3, X } from 'lucide-react'
import {
  memo,
  type PointerEvent as ReactPointerEvent,
  useEffect,
  useRef,
  useState,
} from 'react'

import { formatCloseFailureSummary } from '#async-action-close-summary'
import { useOptionalAsyncActionFeedback } from '#async-action-feedback'
import {
  type AsyncAction,
  isAsyncActionFailureStatus,
} from '#async-action-model'
import { AsyncActionItem } from '#components/async-action-item'
import { InboxItemCloseFailure } from '#components/inbox-item-close-failure'
import { InboxItemRow } from '#components/inbox-item-row'
import { SessionRow } from '#components/session-row'
import type { InboxItem } from '#inbox-items'
import type { Session } from '#types'

function closeFailureReason(action: AsyncAction) {
  if (action.kind === 'close' && action.checks !== undefined) {
    return formatCloseFailureSummary(action.checks)
  }
  return action.message ?? action.error ?? 'Unknown error'
}

export const InboxSessionListItem = memo(function InboxSessionListItem({
  session,
  item,
  selectedId,
  selectedGroupId = null,
  rowGroupId = null,
  onSelect,
  isMobile,
  onLater,
  onCloseSession,
  onOpenActions,
  defaultSwiped = false,
  defaultDragOffset = 0,
}: {
  session: Session
  // Makes the row stand for one thing the session waits for.
  item?: InboxItem | undefined
  selectedId: string | null
  selectedGroupId?: string | null
  rowGroupId?: string | null
  onSelect: (id: string, groupId?: string | null) => void
  isMobile: boolean
  onLater?: ((id: string) => void) | undefined
  onCloseSession?: ((id: string) => void) | undefined
  // `item` is the item of the row, if it stands for one.
  onOpenActions?: ((session: Session, item?: InboxItem) => void) | undefined
  defaultSwiped?: boolean
  defaultDragOffset?: number
}) {
  const selected = session.id === selectedId && rowGroupId === selectedGroupId
  const showLaterAction = onLater !== undefined
  // An item of a Done session closes like any other item.
  const showCloseAction =
    onCloseSession !== undefined &&
    (item !== undefined || session.category !== 'done')
  const swipeWidth = (showLaterAction ? 88 : 0) + (showCloseAction ? 88 : 0)
  const [swiped, setSwiped] = useState(defaultSwiped)
  const [dragOffset, setDragOffset] = useState(
    defaultSwiped
      ? -swipeWidth
      : Math.max(-swipeWidth, Math.min(0, defaultDragOffset)),
  )
  const pointerStart = useRef<{
    pointerId: number
    x: number
    y: number
    baseX: number
  } | null>(null)
  const longPressTimer = useRef<{
    pointerId: number
    timeout: ReturnType<typeof setTimeout>
  } | null>(null)
  const suppressClick = useRef(false)
  const feedback = useOptionalAsyncActionFeedback()
  const closeAction = feedback?.actions.find(
    (action) =>
      (action.kind === 'close' || action.kind === 'discard') &&
      action.sessionId === session.id,
  )
  const canShowActions =
    isMobile &&
    (onLater !== undefined ||
      onCloseSession !== undefined ||
      onOpenActions !== undefined)
  const swipeActionsVisible = swiped || dragOffset < 0

  useEffect(
    () => () => {
      if (longPressTimer.current !== null) {
        clearTimeout(longPressTimer.current.timeout)
      }
    },
    [],
  )

  function clearLongPress(pointerId?: number) {
    const timer = longPressTimer.current
    if (
      timer === null ||
      (pointerId !== undefined && timer.pointerId !== pointerId)
    ) {
      return
    }
    clearTimeout(timer.timeout)
    longPressTimer.current = null
  }

  function handlePointerDown(event: ReactPointerEvent<HTMLButtonElement>) {
    if (!canShowActions || event.button !== 0) return
    const activePointer = pointerStart.current
    if (activePointer !== null && activePointer.pointerId !== event.pointerId) {
      clearLongPress(activePointer.pointerId)
      pointerStart.current = null
      suppressClick.current = true
      setDragOffset(swiped ? -swipeWidth : 0)
      return
    }
    clearLongPress()
    suppressClick.current = false
    pointerStart.current = {
      pointerId: event.pointerId,
      x: event.clientX,
      y: event.clientY,
      baseX: swiped ? -swipeWidth : 0,
    }
    setDragOffset(swiped ? -swipeWidth : 0)
    if (event.pointerType === 'touch' && onOpenActions !== undefined) {
      const pointerId = event.pointerId
      const timeout = setTimeout(() => {
        if (
          pointerStart.current?.pointerId !== pointerId ||
          longPressTimer.current?.pointerId !== pointerId
        ) {
          return
        }
        longPressTimer.current = null
        suppressClick.current = true
        pointerStart.current = null
        setSwiped(false)
        setDragOffset(0)
        onOpenActions(session, item)
      }, 500)
      longPressTimer.current = { pointerId, timeout }
    }
  }

  function handlePointerMove(event: ReactPointerEvent<HTMLButtonElement>) {
    const start = pointerStart.current
    if (start === null || start.pointerId !== event.pointerId) return
    const deltaX = event.clientX - start.x
    const deltaY = event.clientY - start.y
    if (Math.abs(deltaY) > 10 && Math.abs(deltaY) > Math.abs(deltaX)) {
      clearLongPress(event.pointerId)
      pointerStart.current = null
      suppressClick.current = true
      setDragOffset(start.baseX)
      return
    }
    if (Math.abs(deltaX) > 8) clearLongPress(event.pointerId)
    if (Math.abs(deltaX) > Math.abs(deltaY)) {
      setDragOffset(Math.max(-swipeWidth, Math.min(0, start.baseX + deltaX)))
    }
  }

  function handlePointerUp(event: ReactPointerEvent<HTMLButtonElement>) {
    const start = pointerStart.current
    if (start === null || start.pointerId !== event.pointerId) return
    clearLongPress(event.pointerId)
    pointerStart.current = null
    const deltaX = event.clientX - start.x
    if (Math.abs(deltaX) >= 35) {
      suppressClick.current = true
      const nextSwiped = deltaX < -55 || (swiped && deltaX < 35)
      setSwiped(nextSwiped)
      setDragOffset(nextSwiped ? -swipeWidth : 0)
      return
    }
    setDragOffset(swiped ? -swipeWidth : 0)
  }

  return (
    <li className={`session-list-item${swiped ? ' is-swiped' : ''}`}>
      {canShowActions ? (
        <div
          className="inbox-row-swipe-actions"
          aria-hidden={!swiped}
          style={{
            clipPath: `inset(0 0 0 ${String(swipeWidth + dragOffset)}px)`,
          }}
        >
          {!swipeActionsVisible || !showLaterAction ? null : (
            <Button
              type="button"
              variant="plain"
              aria-label={`Later: ${session.title}`}
              tabIndex={swiped ? 0 : -1}
              onClick={() => {
                setSwiped(false)
                setDragOffset(0)
                onLater(session.id)
              }}
            >
              <Clock3 aria-hidden="true" size={18} />
              Later
            </Button>
          )}
          {!swipeActionsVisible || !showCloseAction ? null : (
            <Button
              type="button"
              variant="plain"
              aria-label={`Close: ${session.title}`}
              tabIndex={swiped ? 0 : -1}
              onClick={() => {
                setSwiped(false)
                setDragOffset(0)
                onCloseSession(session.id)
              }}
            >
              <X aria-hidden="true" size={18} />
              Close
            </Button>
          )}
        </div>
      ) : null}
      <Button
        type="button"
        variant="plain"
        className={`session-row cursor-pointer category-${session.category}${selected ? ' is-selected' : ''}`}
        data-session-row=""
        onContextMenu={(event) => {
          if (!canShowActions || onOpenActions === undefined) return
          event.preventDefault()
          clearLongPress()
          pointerStart.current = null
          suppressClick.current = true
          onOpenActions(session, item)
        }}
        onPointerDown={handlePointerDown}
        onPointerMove={handlePointerMove}
        onPointerUp={handlePointerUp}
        onPointerCancel={(event) => {
          const start = pointerStart.current
          if (start === null || start.pointerId !== event.pointerId) return
          clearLongPress(event.pointerId)
          pointerStart.current = null
          setDragOffset(swiped ? -swipeWidth : 0)
        }}
        style={
          canShowActions
            ? { transform: `translateX(${String(dragOffset)}px)` }
            : undefined
        }
        aria-current={selected ? 'true' : undefined}
        onClick={() => {
          if (suppressClick.current) {
            suppressClick.current = false
            return
          }
          onSelect(session.id, rowGroupId)
        }}
      >
        {item === undefined ? (
          <SessionRow session={session} density="full" isMobile={isMobile} />
        ) : (
          <InboxItemRow
            item={item}
            isMobile={isMobile}
            closing={
              closeAction?.status === 'closing' ||
              closeAction?.status === 'deleting'
            }
          />
        )}
      </Button>
      {item !== undefined ? (
        closeAction === undefined ||
        !isAsyncActionFailureStatus(closeAction.status) ? null : (
          <InboxItemCloseFailure
            reason={closeFailureReason(closeAction)}
            isMobile={isMobile}
            onRetry={
              closeAction.retryable === false ||
              // A retry would resend the confirmation of changes that are now stale.
              closeAction.status === 'deleteChanged'
                ? undefined
                : () => feedback?.retry(closeAction.id)
            }
          />
        )
      ) : closeAction === undefined ? null : (
        <AsyncActionItem
          action={closeAction}
          form="line"
          onCloseKeepWorktree={() =>
            feedback?.closeWithWorktree(closeAction.id)
          }
          onDiscardChanges={() => feedback?.discardChanges(closeAction.id)}
          onReviewDiscardAgain={() =>
            feedback?.reviewDiscardAgain(closeAction.id)
          }
          onOpenInTerminal={() => feedback?.openInTerminal(closeAction.id)}
          onDetails={() => feedback?.openActivity(closeAction.id)}
          onRetry={() => feedback?.retry(closeAction.id)}
        />
      )}
    </li>
  )
})
