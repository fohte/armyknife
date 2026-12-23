import '#components/pending-cards.css'
import '#components/pending-cards-phone.css'

import { Button } from '@fohte/ui/button'
import { X } from 'lucide-react'
import { useEffect, useRef, useState } from 'react'
import { createPortal } from 'react-dom'

import type {
  CommandOutputRefresh,
  CommandOutputStart,
} from '#components/command-result-message'
import { MobileSheet } from '#components/mobile-sheet'
import { PendingCardGroups } from '#components/pending-card-groups'
import {
  countFor,
  finishedReviewKeys,
  isLater,
  kindOf,
  listedCards,
  pendingGroups,
  pendingItems,
  pendingReviews,
  senderOf,
  titleOf,
} from '#components/pending-cards-model'
import type { PermissionRequestIdentity } from '#components/permission-card'
import { useSessionElapsedStore } from '#components/session-elapsed-context'
import { useFoldedPendingCards } from '#components/use-folded-pending-cards'
import {
  usePendingCardSelection,
  useRequestedPendingCard,
} from '#components/use-pending-card-selection'
import { WebUiPane } from '#components/web-ui-pane'
import { useTextFieldFocused } from '#mobile-layout'
import type { PendingCard, Session, SessionActions } from '#types'

const ESCAPE_OWNERS =
  'dialog, [role="dialog"], [aria-modal="true"], [role="menu"], [role="listbox"]'

type PendingCardsProps = {
  session: Session
  sessions: readonly Session[]
  cards: readonly PendingCard[]
  pendingCardOperationKeys?: readonly string[]
  isMobile: boolean
  hiddenReviews?: boolean
  defaultOpen?: boolean
  defaultFolded?: boolean
  // The row to open the list on and select, until it has been shown.
  requestedKey?: string | null
  onRequestedKeyHandled?: () => void
  onOpenChange: (open: boolean) => void
  actions: SessionActions | null
  actionsReady: boolean
  onAction: (
    action: string,
    payload?: Record<string, unknown>,
    permissionIdentity?: PermissionRequestIdentity,
    targetSessionId?: string,
  ) => Promise<boolean>
  onSelectSession: (id: string) => void
  onCardEditingChange: (editing: boolean) => void
  onCommandExecuted?: CommandOutputRefresh
  onCommandStarted?: CommandOutputStart
}

export function PendingCards({
  session,
  sessions,
  cards,
  pendingCardOperationKeys = [],
  isMobile,
  hiddenReviews = false,
  defaultOpen = false,
  defaultFolded = false,
  requestedKey = null,
  onRequestedKeyHandled,
  onOpenChange,
  actions,
  actionsReady,
  onAction,
  onSelectSession,
  onCardEditingChange,
  onCommandExecuted,
  onCommandStarted,
}: PendingCardsProps) {
  const elapsedStore = useSessionElapsedStore()
  const reviews = hiddenReviews
    ? []
    : pendingReviews(sessions, session.id, elapsedStore)
  const [open, setOpen] = useState(defaultOpen)
  const [crit, setCrit] = useState<{
    url: string
    exposedUrl: string | null
  } | null>(null)
  const rootRef = useRef<HTMLDivElement>(null)
  const lineRef = useRef<HTMLButtonElement>(null)
  const [editingKey, setEditingKey] = useState<string | null>(null)
  const groups = pendingGroups(
    pendingItems(listedCards(cards, pendingCardOperationKeys), reviews),
  )
  const items = groups.flatMap((group) => group.items)
  const active = items.filter((item) => !isLater(item))
  const later = items.filter(isLater)
  const { folded, fold, unfold } = useFoldedPendingCards({
    sessionId: session.id,
    itemKeys: items.map(({ key }) => key),
    waitingKeys: active.map(({ key }) => key),
    finishedKeys: finishedReviewKeys(sessions),
    defaultFolded,
  })
  const typing = useTextFieldFocused(isMobile)
  const { expandedKey, setSelectionKey } = usePendingCardSelection(
    items.map(({ key }) => key),
    active.map(({ key }) => key),
    open,
  )

  const requestedRowRef = useRequestedPendingCard({
    requestedKey,
    onRequestedKeyHandled,
    setOpen,
    setSelectionKey,
  })

  const isOnlyLater = active.length === 0 && later.length > 0
  const head = isOnlyLater
    ? `${String(later.length)} for later`
    : `${String(active.length)} waiting for you`
  // Rows under the line, with none of them opened.
  const inline = !open && !isOnlyLater && !folded && !typing
  // The rows under the line already carry the title of a single item.
  const single = !inline && (isOnlyLater ? later : active).length === 1
  const mainItem = (isOnlyLater ? later : active)[0]
  const counts = [
    countFor(items, 'proposal', 'proposal', 'proposals'),
    countFor(items, 'todo', 'to-do', 'to-dos'),
    reviews.length === 0
      ? ''
      : `${String(reviews.length)} review${reviews.length === 1 ? '' : 's'}`,
  ].filter((count) => count !== '')
  const detail = single
    ? titleOf(mainItem)
    : isOnlyLater
      ? ''
      : counts.join(' · ')
  const sender =
    single && mainItem !== undefined ? senderOf(mainItem) : undefined
  const kind = single ? kindOf(mainItem) : head
  const lineLabel = isOnlyLater ? (single ? 'To-do · later' : head) : kind

  useEffect(() => {
    if (items.length === 0 && open) setOpen(false)
  }, [items.length, open])

  useEffect(() => {
    onOpenChange(open)
  }, [onOpenChange, open])

  useEffect(() => {
    if (editingKey !== null && (!open || expandedKey !== editingKey)) {
      setEditingKey(null)
      onCardEditingChange(false)
    }
  }, [editingKey, expandedKey, onCardEditingChange, open])

  useEffect(() => {
    if (!open || isMobile || crit !== null) return
    const onKeyDown = (event: KeyboardEvent) => {
      if (
        event.key !== 'Escape' ||
        event.isComposing ||
        (event.target instanceof Element &&
          event.target.closest(ESCAPE_OWNERS) !== null)
      ) {
        return
      }
      event.preventDefault()
      event.stopPropagation()
      if (rootRef.current?.contains(document.activeElement) === true) {
        lineRef.current?.focus()
      }
      setOpen(false)
      setEditingKey(null)
      onCardEditingChange(false)
    }
    document.addEventListener('keydown', onKeyDown, true)
    return () => {
      document.removeEventListener('keydown', onKeyDown, true)
    }
  }, [crit, isMobile, onCardEditingChange, open])

  const changeEditing = (key: string | null) => {
    setEditingKey(key)
    onCardEditingChange(key !== null)
  }
  const onCardAction: PendingCardsProps['onAction'] = async (
    action,
    payload,
    permissionIdentity,
    targetSessionId,
  ) => {
    const succeeded = await onAction(
      action,
      payload,
      permissionIdentity,
      targetSessionId,
    )
    if (!succeeded && isMobile) setOpen(false)
    if (succeeded || isMobile) changeEditing(null)
    return succeeded
  }

  const renderedGroups = (
    <PendingCardGroups
      groups={groups}
      expandedKey={expandedKey}
      requestedKey={requestedKey}
      requestedRowRef={requestedRowRef}
      onSelectRow={(key) => {
        setSelectionKey(key)
        setOpen(true)
      }}
      onOpenCrit={setCrit}
      onEditingChange={changeEditing}
      session={session}
      actions={actions}
      actionsReady={actionsReady}
      isMobile={isMobile}
      onAction={onCardAction}
      onSelectSession={onSelectSession}
      {...(onCommandExecuted === undefined ? {} : { onCommandExecuted })}
      {...(onCommandStarted === undefined ? {} : { onCommandStarted })}
    />
  )

  return (
    <>
      {items.length === 0 ? null : (
        <>
          <div
            className="pending-cards"
            data-mobile={isMobile ? 'true' : undefined}
            data-later-only={isOnlyLater ? 'true' : undefined}
            data-counts={!single && !isOnlyLater ? 'true' : undefined}
            ref={rootRef}
          >
            <Button
              ref={lineRef}
              type="button"
              variant="plain"
              className="pending-cards-line"
              aria-expanded={open || inline}
              onMouseDown={(event) => {
                // Keeps the field focused, so that the click still sees the
                // keyboard up.
                if (typing) event.preventDefault()
              }}
              onClick={() => {
                changeEditing(null)
                if (open || isOnlyLater) {
                  setOpen(!open)
                  return
                }
                if (typing && document.activeElement instanceof HTMLElement) {
                  document.activeElement.blur()
                }
                if (typing || folded) unfold()
                else fold()
              }}
            >
              <span className="pending-cards-dot" aria-hidden="true" />
              <span className="pending-cards-label">{lineLabel}</span>
              <span className="pending-cards-detail">{detail}</span>
              {sender === undefined || sender.own ? null : (
                <span className="pending-cards-from">{`From ${sender.title}`}</span>
              )}
              {later.length > 0 && !isOnlyLater ? (
                <span className="pending-cards-later-count">
                  · {String(later.length)} later
                </span>
              ) : null}
              <span className="pending-cards-chevron" aria-hidden="true">
                {open || inline ? '▾' : '▴'}
              </span>
            </Button>
            {/* One element for both states, so that a focused row keeps its
                focus when it opens. */}
            {inline || (open && !isMobile) ? (
              <div
                className="pending-cards-list"
                data-inline={inline ? 'true' : undefined}
                role="region"
                aria-label={head}
              >
                {inline ? null : (
                  <div className="pending-cards-header">
                    <h2>{head}</h2>
                  </div>
                )}
                {renderedGroups}
              </div>
            ) : null}
          </div>
          {open && isMobile && crit === null ? (
            <MobileSheet
              label={head}
              className={`pending-cards-sheet${isOnlyLater ? ' pending-cards-sheet--later-only' : ''}`}
              focusContainer
              onClose={() => {
                setOpen(false)
                changeEditing(null)
              }}
            >
              <div className="pending-cards-header">
                <h2>{head}</h2>
                <Button
                  type="button"
                  variant="plain"
                  className="pending-cards-close"
                  aria-label="Close"
                  onClick={() => {
                    setOpen(false)
                    changeEditing(null)
                  }}
                >
                  <X className="size-5" aria-hidden="true" />
                </Button>
              </div>
              {renderedGroups}
            </MobileSheet>
          ) : null}
        </>
      )}
      {crit === null
        ? null
        : createPortal(
            <WebUiPane
              name="crit"
              url={crit.url}
              exposedUrl={crit.exposedUrl}
              size={isMobile ? 'phone' : 'desktop'}
              defaultFullscreen
              closeOnExitFullscreen
              onClose={() => {
                setCrit(null)
              }}
            />,
            document.querySelector('.agent-watch-shell') ?? document.body,
          )}
    </>
  )
}
