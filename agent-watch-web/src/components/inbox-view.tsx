import '#components/later-today.css'

import { type ReactNode, useCallback, useState } from 'react'

import { InboxFilterBar } from '#components/inbox-filter-bar'
import { InboxSortControl } from '#components/inbox-sort-control'
import { InboxViewDialogLayers } from '#components/inbox-view-dialog-layers'
import { MobileNavigationActions } from '#components/mobile-navigation-actions'
import {
  filterInboxItems,
  filterInboxSessions,
  parseInboxFilterQuery,
} from '#inbox-filter'
import { groupInboxItems, listInboxItems } from '#inbox-items'
import { type InboxSort, isListedInInbox, sortInboxSessions } from '#inbox-sort'
import { renderInboxViewSessionSections } from '#inbox-view-session-sections'
import { formatMobileConnectionTime } from '#inbox-view-utils'
import type { SavedInboxViewSummary } from '#saved-inbox-views'
import type { Session } from '#types'
import { useInboxFilterShortcut } from '#use-inbox-filter-shortcut'

const EMPTY_COLLAPSED_LATER_GROUPS: ReadonlySet<string> = new Set()

type InboxViewProps = {
  sort?: InboxSort
  sortStorageAvailable?: boolean
  onSortChange?: (sort: InboxSort) => void
  sessions: readonly Session[]
  selectedId: string | null
  selectedGroupId?: string | null
  loaded: boolean
  error: string | null
  connectionError: string | null
  lastUpdatedAt: number
  onSelect: (id: string, groupId?: string | null) => void
  onLater?: (id: string) => void
  onCloseSession?: (id: string) => void
  laterExpanded: boolean
  onToggleLater: () => void
  collapsedLaterGroupIds?: ReadonlySet<string> | undefined
  onToggleLaterGroup?: ((groupId: string) => void) | undefined
  onToggleToday: (id: string, isToday: boolean) => void
  isMobile: boolean
  doneExpanded: boolean
  onToggleDone: () => void
  onCloseDone?: (sessions: readonly Session[]) => void
  filterQuery?: string
  onFilterQueryChange?: (query: string) => void
  filterDialogOpen?: boolean
  onFilterDialogOpenChange?: (open: boolean) => void
  saveViewOpen?: boolean
  saveViewName?: string
  onSaveViewOpenChange?: (open: boolean) => void
  onSaveViewNameChange?: (name: string) => void
  onSaveView?: (name: string) => void
  savedViews?: readonly SavedInboxViewSummary[]
  onSelectSavedView?: (id: string) => void
  onDeleteSavedView?: (id: string) => boolean
  onOpenNavigation?: () => void
  onOpenPalette?: () => void
  onNewSession?: () => void
  mobileUpdateNotice?: ReactNode
}

export function InboxView({
  sort: inboxSort = 'updated',
  sortStorageAvailable = true,
  onSortChange = () => undefined,
  sessions,
  selectedId,
  selectedGroupId = null,
  loaded,
  error,
  connectionError,
  lastUpdatedAt,
  onSelect,
  onLater,
  onCloseSession,
  laterExpanded,
  onToggleLater,
  collapsedLaterGroupIds = EMPTY_COLLAPSED_LATER_GROUPS,
  onToggleLaterGroup = () => undefined,
  isMobile,
  doneExpanded,
  onToggleDone,
  onCloseDone = () => undefined,
  filterQuery: controlledFilterQuery,
  onFilterQueryChange,
  filterDialogOpen: controlledFilterDialogOpen,
  onFilterDialogOpenChange,
  saveViewOpen = false,
  saveViewName = '',
  onSaveViewOpenChange,
  onSaveViewNameChange,
  onSaveView,
  savedViews = [],
  onSelectSavedView,
  onDeleteSavedView,
  onOpenNavigation = () => undefined,
  onOpenPalette = () => undefined,
  onNewSession = () => undefined,
  mobileUpdateNotice,
}: InboxViewProps) {
  const [sortMenuOpen, setSortMenuOpen] = useState(false)
  const [localFilterQuery, setLocalFilterQuery] = useState('')
  const [localDialogOpen, setLocalDialogOpen] = useState(false)
  const [draftQuery, setDraftQuery] = useState(controlledFilterQuery ?? '')
  const [actionSheet, setActionSheet] = useState<{
    session: Session
    closable: boolean
  } | null>(null)
  // Stable, as the rows that receive it are memoized.
  const openActions = useCallback((session: Session, closable: boolean) => {
    setActionSheet({ session, closable })
  }, [])
  const filterQuery = controlledFilterQuery ?? localFilterQuery
  const filterDialogOpen = controlledFilterDialogOpen ?? localDialogOpen
  const filters = parseInboxFilterQuery(filterQuery)
  const items = listInboxItems(sessions)
  const filteredItems = filterInboxItems(items, filters)
  // Needs action sessions are listed as their items.
  const otherSessions = sessions.filter(
    (session) =>
      isListedInInbox(session) && session.category !== 'needs_action',
  )
  const filteredSessions = filterInboxSessions(otherSessions, filters)
  const done = sortInboxSessions(
    filteredSessions.filter((session) => session.category === 'done'),
    inboxSort,
  )
  const allDone = sessions.filter(
    (session) =>
      session.category === 'done' && (session.todoLaterCount ?? 0) === 0,
  )
  const connected = connectionError === null
  const lastUpdatedTime = formatMobileConnectionTime(lastUpdatedAt)
  const later = sortInboxSessions(
    filteredSessions.filter((session) => session.category === 'later'),
    inboxSort,
  )
  const setFilterQuery = useCallback(
    (query: string) => {
      if (onFilterQueryChange !== undefined) {
        onFilterQueryChange(query)
      } else {
        setLocalFilterQuery(query)
      }
    },
    [onFilterQueryChange],
  )
  const setFilterDialogOpen = useCallback(
    (open: boolean) => {
      if (onFilterDialogOpenChange !== undefined) {
        onFilterDialogOpenChange(open)
      } else {
        setLocalDialogOpen(open)
      }
    },
    [onFilterDialogOpenChange],
  )
  const openFilterDialog = useCallback(() => {
    setDraftQuery(filterQuery)
    setFilterDialogOpen(true)
  }, [filterQuery, setFilterDialogOpen])

  useInboxFilterShortcut(filterDialogOpen, openFilterDialog)

  return (
    <section className="inbox-view" aria-labelledby="inbox-title">
      <div className="mobile-inbox-brand">
        <span className="brand-mark" aria-hidden="true">
          &gt;
        </span>
        <span className="mobile-inbox-brand-title">agent watch</span>
        <span className="mobile-inbox-connection">
          <span
            className={`mobile-inbox-connection-dot${connected ? '' : ' is-disconnected'}`}
            aria-hidden="true"
          />
          {connected
            ? `Connected · ${lastUpdatedTime}`
            : `Disconnected · Last updated ${lastUpdatedTime}`}
        </span>
        {isMobile ? (
          <MobileNavigationActions
            onOpenNavigation={onOpenNavigation}
            onOpenPalette={onOpenPalette}
            onNewSession={onNewSession}
          />
        ) : null}
      </div>
      {isMobile ? mobileUpdateNotice : null}
      <header className="view-header">
        <h1 id="inbox-title">
          Inbox{' '}
          <span
            className={`inbox-title-count${items.length === 0 ? ' is-empty' : ''}`}
          >
            {items.length}
          </span>
        </h1>
        <InboxSortControl
          sort={inboxSort}
          storageAvailable={sortStorageAvailable}
          isMobile={isMobile}
          open={sortMenuOpen}
          onOpenChange={setSortMenuOpen}
          onSortChange={onSortChange}
        />
      </header>
      <InboxFilterBar
        filters={filters}
        matchingItemCount={filteredItems.length}
        totalItemCount={items.length}
        onFilterQueryChange={setFilterQuery}
        onOpenFilterDialog={openFilterDialog}
        saveViewOpen={saveViewOpen}
        saveViewName={saveViewName}
        onSaveViewOpenChange={onSaveViewOpenChange}
        onSaveViewNameChange={onSaveViewNameChange}
        onSaveView={onSaveView}
        isMobile={isMobile}
        query={filterQuery}
      />
      {renderInboxViewSessionSections({
        error,
        loaded,
        rowCount: items.length + otherSessions.length,
        filteredRowCount: filteredItems.length + filteredSessions.length,
        itemGroups: groupInboxItems(filteredItems, inboxSort),
        later,
        laterExpanded,
        onToggleLater,
        collapsedLaterGroupIds,
        onToggleLaterGroup,
        done,
        doneExpanded,
        allDone,
        onToggleDone,
        onCloseDone,
        selectedId,
        selectedGroupId,
        onSelect,
        isMobile,
        onLater,
        onCloseSession,
        onOpenActions: openActions,
        groupByProject: inboxSort === 'project',
      })}
      <footer className="inbox-footer" aria-label="Keyboard shortcuts">
        <span>
          <kbd>j</kbd> <kbd>k</kbd> Move
        </span>
        <span>
          <kbd>E</kbd> Close
        </span>
        <span>
          <kbd>⇧B</kbd> Board
        </span>
      </footer>
      <InboxViewDialogLayers
        sessions={sessions}
        savedViews={savedViews}
        onSelectSavedView={(id) => {
          onSelectSavedView?.(id)
          setFilterDialogOpen(false)
        }}
        onDeleteSavedView={onDeleteSavedView}
        mobile={isMobile}
        filterDialogOpen={filterDialogOpen}
        draftQuery={draftQuery}
        onDraftQueryChange={setDraftQuery}
        onApplyFilter={() => {
          setFilterQuery(draftQuery)
          setFilterDialogOpen(false)
        }}
        onCloseFilter={() => {
          setFilterDialogOpen(false)
        }}
        actionSheetSession={actionSheet?.session ?? null}
        onLater={onLater}
        onCloseSession={
          actionSheet?.closable === false ? undefined : onCloseSession
        }
        onDismissActions={() => {
          setActionSheet(null)
        }}
      />
    </section>
  )
}
