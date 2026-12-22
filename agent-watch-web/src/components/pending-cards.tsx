import '#components/pending-cards.css'

import { Button } from '@fohte/ui/button'
import { X } from 'lucide-react'
import { useEffect, useRef, useState } from 'react'
import { createPortal } from 'react-dom'

import type {
  CommandOutputRefresh,
  CommandOutputStart,
} from '#components/command-result-message'
import { ConversationMessageRow } from '#components/conversation-message-row'
import { MarkdownCommandContextProvider } from '#components/markdown-command-context'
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
  onCommandExecuted?: CommandOutputRefresh
  onCommandStarted?: CommandOutputStart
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

function PendingCardFrom({
  id,
  title,
  onSelectSession,
}: {
  id: string
  title: string
  onSelectSession: (id: string) => void
}) {
  return (
    <a
      className="pending-card-from"
      href={`#${encodeURIComponent(id)}`}
      onClick={(event) => {
        event.preventDefault()
        onSelectSession(id)
      }}
    >
      <span>{`From ${title} ↗`}</span>
    </a>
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
  onCommandExecuted,
  onCommandStarted,
}: PendingCardsProps) {
  const elapsedStore = useSessionElapsedStore()
  const reviews = hiddenReviews
    ? []
    : pendingReviews(sessions, session.id, elapsedStore)
  const [open, setOpen] = useState(defaultOpen)
  const [selectionKey, setSelectionKey] = useState<string | null>(null)
  const previousItemKeys = useRef<string[]>([])
  const [crit, setCrit] = useState<{
    url: string
    exposedUrl: string | null
  } | null>(null)
  const rootRef = useRef<HTMLDivElement>(null)
  const lineRef = useRef<HTMLButtonElement>(null)
  const [editingKey, setEditingKey] = useState<string | null>(null)
  const items: PendingItem[] = [
    ...cards.map((card) => ({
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
  const itemKeys = items.map(({ key }) => key)
  const itemKeysSignature = itemKeys.join('\u0000')
  const currentItemKeys = new Set(itemKeys)
  const selectedIndex = items.findIndex(({ key }) => key === selectionKey)
  const previousSelectionIndex =
    !open || selectionKey === null
      ? -1
      : previousItemKeys.current.indexOf(selectionKey)
  const nextAfterSelection =
    previousSelectionIndex < 0
      ? undefined
      : previousItemKeys.current
          .slice(previousSelectionIndex + 1)
          .find((key) => currentItemKeys.has(key))
  const expandedKey = open
    ? selectedIndex >= 0
      ? selectionKey
      : (nextAfterSelection ?? itemKeys[0])
    : null
  const openIndex = items.findIndex(({ key }) => key === expandedKey)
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
  const lineLabel = isOnlyLater ? (single ? 'To-do · later' : head) : kind

  useEffect(() => {
    if (!open) {
      if (selectionKey !== null) setSelectionKey(null)
      previousItemKeys.current =
        itemKeysSignature === '' ? [] : itemKeysSignature.split('\u0000')
      return
    }
    if (selectionKey !== expandedKey) setSelectionKey(expandedKey ?? null)
    previousItemKeys.current =
      itemKeysSignature === '' ? [] : itemKeysSignature.split('\u0000')
  }, [expandedKey, itemKeysSignature, open, selectionKey])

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
    const cardRowAction = async (
      action: string,
      payload?: Record<string, unknown>,
      permissionIdentity?: PermissionRequestIdentity,
      targetSessionId?: string,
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
      if (succeeded) {
        setEditingKey(null)
        onCardEditingChange(false)
      }
      return succeeded
    }
    const cardRow =
      item.kind === 'card' ? (
        <ConversationMessageRow
          actions={actions}
          actionsReady={actionsReady}
          cardPresentation="pending"
          isMobile={isMobile}
          message={cardMessage(item.card)}
          imageSources={item.card.imageSources}
          pendingAction={null}
          openInTerminalStatus={null}
          onAction={cardRowAction}
          onOpenInTerminal={() => undefined}
          onSelectSession={onSelectSession}
          sessionEngine={session.engine}
          sessionId={item.card.sessionId}
          now={new Date()}
        />
      ) : null
    const cardContent =
      item.kind !== 'card' || cardRow === null ? null : item.card.own ===
        true ? (
        <MarkdownCommandContextProvider
          sessionId={item.card.sessionId}
          sessionTitle={item.card.sessionTitle}
          {...(onCommandExecuted === undefined ? {} : { onCommandExecuted })}
          {...(onCommandStarted === undefined ? {} : { onCommandStarted })}
        >
          {cardRow}
        </MarkdownCommandContextProvider>
      ) : (
        cardRow
      )
    return (
      <div className="pending-card-row" key={item.key}>
        <Button
          type="button"
          variant="plain"
          className="pending-card-row-trigger"
          aria-expanded={expanded}
          onClick={() => {
            setSelectionKey(item.key)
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
              {item.card.own === true ? null : (
                <PendingCardFrom
                  id={item.card.sessionId}
                  title={item.card.sessionTitle}
                  onSelectSession={onSelectSession}
                />
              )}
              {cardContent}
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
              className={`pending-cards-sheet${isOnlyLater ? ' pending-cards-sheet--later-only' : ''}`}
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
