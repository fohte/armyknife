import '#components/pending-cards.css'
import '#components/pending-cards-phone.css'

import { Button } from '@fohte/ui/button'
import { useCallback, useEffect, useRef } from 'react'
import { flushSync } from 'react-dom'

import type {
  CommandOutputRefresh,
  CommandOutputStart,
} from '#components/command-result-message'
import { isImeKey } from '#components/compose-keys'
import { OPEN_COMMAND } from '#components/open-command'
import { PendingCardItem } from '#components/pending-card-item'
import { PendingCardList } from '#components/pending-card-list'
import { PendingTitle, PendingTitleScope } from '#components/pending-card-title'
import {
  isLater,
  kindOf,
  pendingGroups,
  pendingItems,
  senderOf,
} from '#components/pending-cards-model'
import type { PermissionRequestIdentity } from '#components/permission-card'
import { useSessionConversationKeyboardActive } from '#components/session-conversation-keyboard-context'
import { useListedPendingItems } from '#components/use-listed-pending-items'
import { usePendingCardSelection } from '#components/use-pending-card-selection'
import {
  keepFieldFocused,
  useKeptFocus,
  useRevealedField,
} from '#components/use-pending-cards-layout'
import { WorkingElapsedTime } from '#components/working-elapsed-time'
import { useFocusedTextFieldWithin } from '#mobile-layout'
import type { PendingCard, Session, SessionActions } from '#types'

const ESCAPE_OWNERS = `dialog, [role="dialog"], [aria-modal="true"], [role="menu"], [role="listbox"], .session-info-overlay:not([data-docked]), ${OPEN_COMMAND}`

type PendingCardsProps = {
  session: Session
  sessions: readonly Session[]
  cards: readonly PendingCard[]
  pendingCardOperationKeys?: readonly string[]
  isMobile: boolean
  hiddenReviews?: boolean
  // Says that a turn runs and for how long, in place of the Working band.
  showsWorking?: boolean
  // Starts with the titles shown, or the only item.
  defaultOpen?: boolean
  // Starts with this item shown.
  defaultItemKey?: string
  // Stands for the focused phone field, for states that need the keyboard up.
  defaultTypingIn?: 'card' | undefined
  // The item to open, until it has been shown.
  requestedKey?: string | null
  onRequestedKeyHandled?: () => void
  // Calls `close` as the line is hidden from the screen.
  subscribeHide?: (close: () => void) => () => void
  // Whether an item is opened on screen.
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
  onOpenSessionTab?: (sessionId: string, tabId: string) => void
  onCommandExecuted?: CommandOutputRefresh
  onCommandStarted?: CommandOutputStart
}

// One line for what waits, however much there is, which opens the titles or one
// item above it.
export function PendingCards({
  session,
  sessions,
  cards,
  pendingCardOperationKeys,
  isMobile,
  hiddenReviews,
  showsWorking = false,
  defaultOpen = false,
  defaultItemKey,
  defaultTypingIn,
  requestedKey = null,
  onRequestedKeyHandled,
  subscribeHide,
  onOpenChange,
  actions,
  actionsReady,
  onAction,
  onSelectSession,
  onOpenSessionTab,
  onCommandExecuted,
  onCommandStarted,
}: PendingCardsProps) {
  const sessionConversationKeyboardActive =
    useSessionConversationKeyboardActive()
  const { reviews, listed: oldestFirst } = useListedPendingItems({
    session,
    sessions,
    cards,
    pendingCardOperationKeys,
    hiddenReviews,
  })
  const rootRef = useRef<HTMLDivElement>(null)
  const allItems = pendingItems(cards, reviews)
  const groups = pendingGroups(oldestFirst)
  // In the order of the list, which answering follows.
  const items = groups.flatMap((group) => group.items)
  const waiting = oldestFirst.filter((item) => !isLater(item))
  const later = oldestFirst.filter(isLater)
  const { view, expandedKey, setView } = usePendingCardSelection({
    items,
    allItems,
    defaultView:
      defaultItemKey !== undefined
        ? { key: defaultItemKey }
        : defaultOpen
          ? { key: null }
          : null,
  })
  const focusedInCard = useFocusedTextFieldWithin(isMobile, rootRef)
  const typingInCard = defaultTypingIn === 'card' || focusedInCard
  const openedItem = items.find((item) => item.key === expandedKey)
  const shown =
    view !== null &&
    items.length > 0 &&
    (view.key === null || openedItem !== undefined)
  const shownKey = shown ? (openedItem?.key ?? null) : null
  const contentOpen = shownKey !== null

  useEffect(() => {
    if (requestedKey !== null) setView({ key: requestedKey })
  }, [requestedKey, setView])
  useEffect(() => {
    if (requestedKey !== null && requestedKey === shownKey) {
      onRequestedKeyHandled?.()
    }
  }, [onRequestedKeyHandled, requestedKey, shownKey])
  useRevealedField(rootRef, typingInCard)
  useKeptFocus(rootRef, shown, shownKey)

  useEffect(() => {
    onOpenChange(contentOpen)
  }, [contentOpen, onOpenChange])

  const close = useCallback(() => {
    setView(null)
  }, [setView])

  useEffect(() => {
    if (!shown || isMobile) return
    const onKeyDown = (event: KeyboardEvent) => {
      if (
        !sessionConversationKeyboardActive ||
        event.key !== 'Escape' ||
        isImeKey(event) ||
        (event.target instanceof Element &&
          event.target.closest(ESCAPE_OWNERS) !== null)
      ) {
        return
      }
      event.preventDefault()
      event.stopPropagation()
      close()
    }
    document.addEventListener('keydown', onKeyDown, true)
    return () => {
      document.removeEventListener('keydown', onKeyDown, true)
    }
  }, [close, isMobile, sessionConversationKeyboardActive, shown])

  useEffect(
    () =>
      subscribeHide?.(() => {
        // The height below the conversation is measured right after.
        flushSync(close)
      }),
    [close, subscribeHide],
  )

  if (items.length === 0) return null

  const isOnlyLater = waiting.length === 0
  const main = isOnlyLater ? later : waiting
  const first = main[0]
  const head = isOnlyLater
    ? `${String(later.length)} for later`
    : `${String(waiting.length)} waiting for you`
  // The only item is named by its kind, until it is opened.
  const counted = main.length > 1 || shown
  const sender = first === undefined ? undefined : senderOf(first)

  return (
    <div
      className="pending-cards"
      data-mobile={isMobile ? 'true' : undefined}
      data-later-only={isOnlyLater ? 'true' : undefined}
      data-typing={typingInCard ? 'card' : undefined}
      ref={rootRef}
    >
      {shown ? (
        <div
          className="pending-cards-panel"
          role="region"
          aria-label={head}
          onMouseDown={typingInCard ? keepFieldFocused : undefined}
        >
          {openedItem === undefined ? (
            <PendingCardList
              groups={groups}
              onSelect={(key) => {
                setView({ key })
              }}
              onSelectSession={onSelectSession}
            />
          ) : (
            <PendingCardItem
              key={openedItem.key}
              item={openedItem}
              count={items.length}
              session={session}
              actions={actions}
              actionsReady={actionsReady}
              isMobile={isMobile}
              onBack={() => {
                setView({ key: null })
              }}
              onOpenCrit={(review) => {
                onOpenSessionTab?.(review.id, 'crit')
              }}
              onAction={onAction}
              onSelectSession={onSelectSession}
              {...(onCommandExecuted === undefined
                ? {}
                : { onCommandExecuted })}
              {...(onCommandStarted === undefined ? {} : { onCommandStarted })}
            />
          )}
        </div>
      ) : null}
      <Button
        type="button"
        variant="plain"
        className="pending-cards-line"
        aria-expanded={shown}
        onClick={() => {
          if (shown) close()
          else setView({ key: null })
        }}
      >
        <span className="pending-cards-dot" aria-hidden="true" />
        <span className="pending-cards-label">
          {counted ? head : `${kindOf(first)}${isOnlyLater ? ' · later' : ''}`}
        </span>
        {shown || first === undefined ? null : (
          <>
            {counted ? (
              <span className="pending-cards-kind">{`${kindOf(first)} ·`}</span>
            ) : null}
            <span className="pending-cards-detail">
              <PendingTitleScope item={first}>
                <PendingTitle item={first} as="still" />
              </PendingTitleScope>
            </span>
            {sender === undefined || sender.own ? null : (
              <span className="pending-cards-from">{`From ${sender.title}`}</span>
            )}
          </>
        )}
        {later.length > 0 && !isOnlyLater ? (
          <span className="pending-cards-later-count">
            · {String(later.length)} later
          </span>
        ) : null}
        {showsWorking ? (
          <span className="pending-cards-working">
            <span className="pending-cards-working-dot" aria-hidden="true" />
            <span className="sr-only">Working</span>
            <WorkingElapsedTime
              elapsedSeconds={session.elapsedSeconds}
              sessionId={session.id}
            />
          </span>
        ) : null}
        <span className="pending-cards-toggle">
          {/* The phone says it with the mark and `aria-expanded`. */}
          {isMobile ? null : shown ? 'Hide ' : 'Show '}
          <span aria-hidden="true">{shown ? '▾' : '▴'}</span>
        </span>
      </Button>
    </div>
  )
}
