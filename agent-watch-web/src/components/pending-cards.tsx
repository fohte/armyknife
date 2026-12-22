import '#components/pending-cards.css'

import { Button } from '@fohte/ui/button'
import { X } from 'lucide-react'
import { useEffect, useRef, useState } from 'react'
import { createPortal } from 'react-dom'

import { ConversationMessageRow } from '#components/conversation-message-row'
import { MobileSheet } from '#components/mobile-sheet'
import {
  countFor,
  isLater,
  itemKey,
  kindOf,
  type PendingItem,
  type PendingReview,
  pendingReviews,
  titleOf,
} from '#components/pending-cards-model'
import type { PermissionRequestIdentity } from '#components/permission-card'
import {
  useSessionElapsedStartedAt,
  useSessionElapsedStore,
} from '#components/session-elapsed-context'
import { WebUiPane } from '#components/web-ui-pane'
import type { PendingCard, Session, SessionActions } from '#types'
import { useLiveElapsedOffsetSeconds } from '#use-live-elapsed-offset-seconds'

const ESCAPE_OWNERS =
  '[role="dialog"], [aria-modal="true"], [role="menu"], [role="listbox"]'

type PendingCardsProps = {
  session: Session
  sessions: readonly Session[]
  cards: readonly PendingCard[]
  isMobile: boolean
  hiddenReviews?: boolean
  defaultOpen?: boolean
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
}

function WaitingDuration({ session }: { session: Session }) {
  const startedAt = useSessionElapsedStartedAt(session.id)
  const seconds =
    session.elapsedSeconds + useLiveElapsedOffsetSeconds(startedAt)
  const minutes = Math.max(1, Math.floor(seconds / 60))
  const duration =
    minutes < 60
      ? `${String(minutes)} 分前から待っています。`
      : `${String(Math.floor(minutes / 60))} 時間前から待っています。`
  return <div className="pending-card-waiting">{duration}</div>
}

function PendingReviewBody({
  review,
  onSelectSession,
  onOpenCrit,
}: {
  review: PendingReview
  onSelectSession: (id: string) => void
  onOpenCrit: () => void
}) {
  return (
    <div className="pending-card-body">
      <a
        className="pending-card-from"
        href={`#${encodeURIComponent(review.id)}`}
        onClick={(event) => {
          event.preventDefault()
          onSelectSession(review.id)
        }}
      >
        <span>{`From ${review.title} ↗`}</span>
      </a>
      <WaitingDuration session={review.session} />
      <Button
        type="button"
        variant="solid"
        className="pending-card-review-open"
        onClick={onOpenCrit}
      >
        Review in crit →
      </Button>
    </div>
  )
}

export function PendingCards({
  session,
  sessions,
  cards,
  isMobile,
  hiddenReviews = false,
  defaultOpen = false,
  onOpenChange,
  actions,
  actionsReady,
  onAction,
  onSelectSession,
  onCardEditingChange,
}: PendingCardsProps) {
  const elapsedStore = useSessionElapsedStore()
  const reviews = hiddenReviews
    ? []
    : pendingReviews(sessions, session.id, elapsedStore)
  const [open, setOpen] = useState(defaultOpen)
  const [selection, setSelection] = useState<{
    key: string
    index: number
  } | null>(null)
  const [dismissed, setDismissed] = useState<ReadonlySet<string>>(
    () => new Set(),
  )
  const [crit, setCrit] = useState<{
    url: string
    exposedUrl: string | null
  } | null>(null)
  const rootRef = useRef<HTMLDivElement>(null)
  const lineRef = useRef<HTMLButtonElement>(null)
  const [editingKey, setEditingKey] = useState<string | null>(null)
  const visibleCards = cards.filter((card) => !dismissed.has(itemKey(card)))
  const items: PendingItem[] = [
    ...visibleCards.map((card) => ({
      kind: 'card' as const,
      key: itemKey(card),
      card,
      waitingSince: Date.parse(card.item.createdAt) || 0,
    })),
    ...reviews.map((review) => ({
      kind: 'review' as const,
      key: `review:${review.id}`,
      review,
      waitingSince: review.waitingSince,
    })),
  ].sort(
    (left, right) =>
      Number(isLater(left)) - Number(isLater(right)) ||
      left.waitingSince - right.waitingSince ||
      left.key.localeCompare(right.key, 'en'),
  )
  const selectedIndex = items.findIndex(({ key }) => key === selection?.key)
  const openIndex =
    selectedIndex < 0
      ? Math.min(selection?.index ?? 0, items.length - 1)
      : selectedIndex
  const expandedKey = items[openIndex]?.key
  const active = items.filter((item) => !isLater(item))
  const later = items.filter(isLater)
  const isOnlyLater = active.length === 0 && later.length > 0
  const head = isOnlyLater
    ? `${String(later.length)} for later`
    : `${String(active.length)} waiting for you`
  const single = (isOnlyLater ? later : active).length === 1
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
  const kind = single ? kindOf(mainItem) : head
  const lineLabel = isOnlyLater ? 'To-do · later' : kind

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

  const renderedRows = items.map((item, index) => {
    const expanded = index === openIndex
    const title = titleOf(item)
    const sub = isLater(item)
      ? `later${item.kind === 'card' && item.card.item.addedFolded === true ? ' · set by the session' : ''}`
      : !expanded && item.kind === 'card' && item.card.own !== true
        ? `From ${item.card.sessionTitle}`
        : !expanded && item.kind === 'review'
          ? `From ${item.review.title}`
          : ''
    return (
      <div className="pending-card-row" key={item.key}>
        <Button
          type="button"
          variant="plain"
          className="pending-card-row-trigger"
          aria-expanded={expanded}
          onClick={() => {
            setSelection({ key: item.key, index })
          }}
        >
          <span className="pending-card-row-kind">{kindOf(item)}</span>
          <span className="pending-card-row-heading">
            <strong>{title}</strong>
            {sub === '' ? null : <span>{sub}</span>}
          </span>
          <span className="pending-card-row-chevron" aria-hidden="true">
            {expanded ? '▾' : '▸'}
          </span>
        </Button>
        {expanded ? (
          item.kind === 'review' ? (
            <PendingReviewBody
              review={item.review}
              onSelectSession={onSelectSession}
              onOpenCrit={() => {
                setCrit(item.review)
              }}
            />
          ) : (
            <div
              className="pending-card-body"
              onFocusCapture={(event) => {
                if (
                  event.target instanceof HTMLElement &&
                  event.target.matches('textarea, [contenteditable="true"]')
                ) {
                  setEditingKey(item.key)
                  onCardEditingChange(true)
                }
              }}
              onBlurCapture={(event) => {
                if (
                  event.target instanceof HTMLElement &&
                  event.target.matches('textarea, [contenteditable="true"]') &&
                  !(
                    event.relatedTarget instanceof HTMLElement &&
                    event.currentTarget.contains(event.relatedTarget) &&
                    event.relatedTarget.matches(
                      'textarea, [contenteditable="true"]',
                    )
                  )
                ) {
                  setEditingKey(null)
                  onCardEditingChange(false)
                }
              }}
            >
              <ConversationMessageRow
                actions={actions}
                actionsReady={actionsReady}
                isMobile={isMobile}
                message={cardMessage(item.card)}
                imageSources={item.card.imageSources}
                pendingAction={null}
                openInTerminalStatus={null}
                onAction={async (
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
                  if (!succeeded && isMobile) {
                    setOpen(false)
                    setEditingKey(null)
                    onCardEditingChange(false)
                  }
                  if (
                    succeeded &&
                    (action.startsWith('proposals/') ||
                      action.endsWith('/resolve'))
                  ) {
                    setDismissed((current) => new Set([...current, item.key]))
                    setEditingKey(null)
                    onCardEditingChange(false)
                  }
                  return succeeded
                }}
                onOpenInTerminal={() => undefined}
                onSelectSession={onSelectSession}
                sessionEngine={session.engine}
                sessionId={item.card.sessionId}
                now={new Date()}
              />
            </div>
          )
        ) : null}
      </div>
    )
  })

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
              aria-expanded={open}
              onClick={() => {
                setSelection(null)
                setOpen(!open)
                setEditingKey(null)
                onCardEditingChange(false)
              }}
            >
              <span className="pending-cards-dot" aria-hidden="true" />
              <span className="pending-cards-label">{lineLabel}</span>
              <span className="pending-cards-detail">{detail}</span>
              {later.length > 0 && !isOnlyLater ? (
                <span className="pending-cards-later-count">
                  · {String(later.length)} later
                </span>
              ) : null}
              <span className="pending-cards-chevron" aria-hidden="true">
                {open ? '▾' : '▴'}
              </span>
            </Button>
            {open && !isMobile ? (
              <div
                className="pending-cards-list"
                role="region"
                aria-label={head}
              >
                <div className="pending-cards-header">
                  <h2>{head}</h2>
                </div>
                {renderedRows}
              </div>
            ) : null}
          </div>
          {open && isMobile && crit === null ? (
            <MobileSheet
              label={head}
              className="pending-cards-sheet"
              focusContainer
              onClose={() => {
                setOpen(false)
                setEditingKey(null)
                onCardEditingChange(false)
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
                    setEditingKey(null)
                    onCardEditingChange(false)
                  }}
                >
                  <X className="size-5" aria-hidden="true" />
                </Button>
              </div>
              {renderedRows}
            </MobileSheet>
          ) : null}
        </>
      )}
      {crit === null
        ? null
        : createPortal(
            <CritFullscreenPane
              url={crit.url}
              exposedUrl={crit.exposedUrl}
              isMobile={isMobile}
              onClose={() => {
                setCrit(null)
              }}
            />,
            document.querySelector('.agent-watch-shell') ?? document.body,
          )}
    </>
  )
}

function cardMessage(card: PendingCard) {
  const item = card.item
  return card.own === true
    ? item
    : {
        ...item,
        sourceSession: { id: card.sessionId, title: card.sessionTitle },
      }
}

function CritFullscreenPane({
  url,
  exposedUrl,
  isMobile,
  onClose,
}: {
  url: string
  exposedUrl: string | null
  isMobile: boolean
  onClose: () => void
}) {
  return (
    <WebUiPane
      name="crit"
      url={url}
      exposedUrl={exposedUrl}
      size={isMobile ? 'phone' : 'desktop'}
      defaultFullscreen
      closeOnExitFullscreen
      onClose={onClose}
    />
  )
}
