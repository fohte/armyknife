import '#components/pending-cards.css'
import '#components/pending-cards-phone.css'

import { Button } from '@fohte/ui/button'
import { useCallback, useEffect, useRef, useState } from 'react'

import type {
  CommandOutputRefresh,
  CommandOutputStart,
} from '#components/command-result-message'
import { OPEN_COMMAND } from '#components/open-command'
import { PendingCardGroups } from '#components/pending-card-groups'
import { PendingTitle, PendingTitleScope } from '#components/pending-card-title'
import {
  countFor,
  isLater,
  kindOf,
  listedCards,
  pendingGroups,
  pendingItems,
  pendingReviews,
  senderOf,
} from '#components/pending-cards-model'
import type { PermissionRequestIdentity } from '#components/permission-card'
import { useSessionConversationKeyboardActive } from '#components/session-conversation-keyboard-context'
import { useSessionElapsedStore } from '#components/session-elapsed-context'
import { useFoldedPendingCards } from '#components/use-folded-pending-cards'
import {
  usePendingCardSelection,
  useRequestedPendingCard,
} from '#components/use-pending-card-selection'
import {
  OPENED_TRIGGER,
  useOpenedRowInView,
  useRoomAboveLine,
} from '#components/use-pending-cards-layout'
import { useFocusedTextField } from '#mobile-layout'
import type { PendingCard, Session, SessionActions } from '#types'

const ESCAPE_OWNERS = `dialog, [role="dialog"], [aria-modal="true"], [role="menu"], [role="listbox"], ${OPEN_COMMAND}`

type PendingCardsProps = {
  session: Session
  sessions: readonly Session[]
  cards: readonly PendingCard[]
  pendingCardOperationKeys?: readonly string[]
  isMobile: boolean
  hiddenReviews?: boolean
  // A row starts opened.
  defaultOpen?: boolean
  // True starts folded. False also lists the rows when only later to-dos are
  // left, which otherwise start folded.
  defaultFolded?: boolean
  // Stands for the focused phone field, for states that need the keyboard up.
  defaultTypingIn?: 'list' | 'reply'
  // The row to open the list on and select, until it has been shown.
  requestedKey?: string | null
  onRequestedKeyHandled?: () => void
  // Whether a row is opened on screen.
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
  defaultFolded,
  defaultTypingIn,
  requestedKey = null,
  onRequestedKeyHandled,
  onOpenChange,
  actions,
  actionsReady,
  onAction,
  onSelectSession,
  onOpenSessionTab,
  onCardEditingChange,
  onCommandExecuted,
  onCommandStarted,
}: PendingCardsProps) {
  const sessionConversationKeyboardActive =
    useSessionConversationKeyboardActive()
  const elapsedStore = useSessionElapsedStore()
  const reviews = hiddenReviews
    ? []
    : pendingReviews(sessions, session.id, elapsedStore)
  const [open, setOpen] = useState(defaultOpen)
  const rootRef = useRef<HTMLDivElement>(null)
  const slotRef = useRef<HTMLDivElement>(null)
  const listRef = useRef<HTMLDivElement>(null)
  const allItems = pendingItems(cards, reviews)
  const groups = pendingGroups(
    pendingItems(listedCards(cards, pendingCardOperationKeys), reviews),
  )
  const items = groups.flatMap((group) => group.items)
  const active = items.filter((item) => !isLater(item))
  const later = items.filter(isLater)
  const isOnlyLater = active.length === 0 && later.length > 0
  const { folded, fold, unfold } = useFoldedPendingCards({
    sessionId: session.id,
    items,
    waiting: active,
    defaultFolded: defaultFolded === true,
  })
  // Unlike the fold, showing later to-dos alone lasts only while mounted.
  const [laterShown, setLaterShown] = useState(
    defaultOpen || defaultFolded === false,
  )
  const listed = isOnlyLater ? laterShown : !folded
  const focusedField = useFocusedTextField(isMobile, rootRef)
  const typingInList = defaultTypingIn === 'list' || focusedField === 'inside'
  const typingReply = defaultTypingIn === 'reply' || focusedField === 'outside'
  const shown = listed && !typingReply
  const { expandedKey, setSelectionKey } = usePendingCardSelection(
    items.map(({ key }) => key),
    active.map(({ key }) => key),
    open && listed,
  )
  const contentOpen = shown && expandedKey != null
  // The open list covers the conversation, except under the phone keyboard,
  // where it is the only thing kept above it.
  const over = contentOpen && !typingInList

  const requestedRowRef = useRequestedPendingCard({
    requestedKey,
    onRequestedKeyHandled,
    onRequested: (key) => {
      if (isOnlyLater) setLaterShown(true)
      // Also for later rows: a stale fold would hide one taken back from later.
      unfold()
      setOpen(true)
      setSelectionKey(key)
    },
  })
  useRoomAboveLine(slotRef, over || typingInList, typingInList)
  useOpenedRowInView(listRef, expandedKey)

  const head = isOnlyLater
    ? `${String(later.length)} for later`
    : `${String(active.length)} waiting for you`
  // The listed rows already carry the title of a single item.
  const single = !shown && (isOnlyLater ? later : active).length === 1
  const mainItem = (isOnlyLater ? later : active)[0]
  const counts = [
    countFor(items, 'proposal', 'proposal', 'proposals'),
    countFor(items, 'todo', 'to-do', 'to-dos'),
    reviews.length === 0
      ? ''
      : `${String(reviews.length)} review${reviews.length === 1 ? '' : 's'}`,
  ].filter((count) => count !== '')
  const detail =
    single && mainItem !== undefined ? (
      <PendingTitleScope item={mainItem}>
        <PendingTitle item={mainItem} as="still" />
      </PendingTitleScope>
    ) : isOnlyLater ? (
      ''
    ) : (
      counts.join(' · ')
    )
  const sender =
    single && mainItem !== undefined ? senderOf(mainItem) : undefined
  const kind = single ? kindOf(mainItem) : head
  const lineLabel = isOnlyLater ? (single ? 'To-do · later' : head) : kind

  const hasWaiting = allItems.some((item) => !isLater(item))
  const isEmpty = allItems.length === 0
  // Waiting items forget that later ones were shown alone. Not run on a press
  // of the line, which shows them while the last waiting answer is in flight.
  useEffect(() => {
    if (hasWaiting) setLaterShown(false)
  }, [hasWaiting, isOnlyLater])

  // Answering the last waiting item folds the later ones. This reads every
  // card, so that an answer still being sent does not close anything.
  useEffect(() => {
    // `open &&` keeps a row requested in this same commit from being closed again.
    if (open && !hasWaiting && (!laterShown || isEmpty)) setOpen(false)
  }, [hasWaiting, isEmpty, laterShown, open])

  useEffect(() => {
    onOpenChange(contentOpen)
  }, [contentOpen, onOpenChange])

  useEffect(() => {
    onCardEditingChange(typingInList)
  }, [onCardEditingChange, typingInList])

  const closeContent = useCallback(() => {
    const list = listRef.current
    if (list?.contains(document.activeElement) === true) {
      list.querySelector<HTMLElement>(OPENED_TRIGGER)?.focus()
    }
    setOpen(false)
  }, [])

  useEffect(() => {
    if (!contentOpen || isMobile) return
    const onKeyDown = (event: KeyboardEvent) => {
      if (
        !sessionConversationKeyboardActive ||
        event.key !== 'Escape' ||
        event.isComposing ||
        (event.target instanceof Element &&
          event.target.closest(ESCAPE_OWNERS) !== null)
      ) {
        return
      }
      event.preventDefault()
      event.stopPropagation()
      closeContent()
    }
    document.addEventListener('keydown', onKeyDown, true)
    return () => {
      document.removeEventListener('keydown', onKeyDown, true)
    }
  }, [closeContent, contentOpen, isMobile, sessionConversationKeyboardActive])

  const renderGroups = (
    openedKey: string | null | undefined,
    scrollTo: string | null,
  ) => (
    <PendingCardGroups
      groups={groups}
      expandedKey={openedKey}
      requestedKey={scrollTo}
      requestedRowRef={requestedRowRef}
      onSelectRow={(key) => {
        if (key === expandedKey) {
          closeContent()
          return
        }
        setSelectionKey(key)
        setOpen(true)
      }}
      onOpenCrit={(review) => {
        onOpenSessionTab?.(review.id, 'crit')
      }}
      session={session}
      actions={actions}
      actionsReady={actionsReady}
      isMobile={isMobile}
      onAction={onAction}
      onSelectSession={onSelectSession}
      {...(onCommandExecuted === undefined ? {} : { onCommandExecuted })}
      {...(onCommandStarted === undefined ? {} : { onCommandStarted })}
    />
  )

  if (items.length === 0) return null

  return (
    <div
      className="pending-cards"
      data-mobile={isMobile ? 'true' : undefined}
      data-later-only={isOnlyLater ? 'true' : undefined}
      data-counts={!single && !isOnlyLater ? 'true' : undefined}
      data-typing={typingInList ? 'list' : undefined}
      ref={rootRef}
    >
      {listed ? (
        <div
          className="pending-cards-slot"
          data-over={over ? 'true' : undefined}
          // Hidden rather than removed, so that closing the keyboard shows the
          // list as it was.
          hidden={typingReply}
          ref={slotRef}
        >
          <div
            className="pending-cards-list"
            role="region"
            aria-label={head}
            ref={listRef}
            onMouseDown={(event) => {
              // A press that took the focus off the text field would close
              // the keyboard and move what is being pressed.
              if (
                typingInList &&
                event.target instanceof Element &&
                event.target.closest(
                  'textarea, input:not([type="radio"], [type="checkbox"])',
                ) === null
              ) {
                event.preventDefault()
              }
            }}
          >
            {renderGroups(expandedKey, requestedKey)}
          </div>
          {/* Keeps the room of the rows alone under the open list, so that the
              conversation does not change size. */}
          {over ? (
            <div className="pending-cards-sizer" aria-hidden="true" inert>
              {renderGroups(null, null)}
            </div>
          ) : null}
        </div>
      ) : null}
      <Button
        type="button"
        variant="plain"
        className="pending-cards-line"
        aria-expanded={shown}
        onMouseDown={(event) => {
          // Keeps the field focused, so that the click still sees the
          // keyboard up.
          if (typingReply) event.preventDefault()
        }}
        onClick={() => {
          setOpen(false)
          if (shown) {
            if (isOnlyLater) setLaterShown(false)
            else fold()
            return
          }
          if (typingReply && document.activeElement instanceof HTMLElement) {
            document.activeElement.blur()
          }
          if (isOnlyLater) setLaterShown(true)
          unfold()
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
        <span className="pending-cards-toggle">
          {shown ? 'Hide' : 'Show'}{' '}
          <span aria-hidden="true">{shown ? '▾' : '▴'}</span>
        </span>
      </Button>
    </div>
  )
}
