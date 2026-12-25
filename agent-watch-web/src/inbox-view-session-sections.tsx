import { Button } from '@fohte/ui/button'
import type { ComponentProps, ReactNode } from 'react'

import { InboxItemList } from '#components/inbox-item-list'
import { InboxSessionList } from '#components/inbox-session-list'
import type { InboxItemGroup } from '#inbox-items'
import { InboxLaterContent } from '#inbox-later-content'
import { nextReturnLabel } from '#inbox-view-utils'
import type { Session } from '#types'

type InboxViewSessionSectionsProps = {
  error: string | null
  loaded: boolean
  rowCount: number
  filteredRowCount: number
  itemGroups: readonly InboxItemGroup[]
  settled: ComponentProps<typeof InboxItemList>['settled']
  later: readonly Session[]
  laterExpanded: boolean
  onToggleLater: () => void
  collapsedLaterGroupIds: ReadonlySet<string>
  onToggleLaterGroup: (groupId: string) => void
  done: readonly Session[]
  doneExpanded: boolean
  allDone: readonly Session[]
  onToggleDone: () => void
  onCloseDone: (sessions: readonly Session[]) => void
  selectedId: string | null
  selectedGroupId: string | null
  onSelect: (id: string, groupId?: string | null) => void
  isMobile: boolean
  onCloseSession?: ((id: string) => void) | undefined
  onOpenActions: (session: Session) => void
  groupByProject: boolean
  // Ends the list, even below rows, and replaces `No sessions to show.`.
  emptyPane: ReactNode
}

export function renderInboxViewSessionSections({
  error,
  loaded,
  rowCount,
  filteredRowCount,
  itemGroups,
  settled,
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
  onCloseSession,
  onOpenActions,
  groupByProject,
  emptyPane,
}: InboxViewSessionSectionsProps) {
  // A selected item is marked on its own row, not on the rows of its session below.
  const sectionSelectedId = itemGroups.some(({ items }) =>
    items.some(({ key }) => key === selectedGroupId),
  )
    ? null
    : selectedId

  return (
    <div className="inbox-scroll-area">
      {error !== null ? (
        <div className="load-message is-error" role="status">
          <p>{error}</p>
        </div>
      ) : null}
      {!loaded && error === null ? (
        <p className="load-message" role="status">
          Loading sessions…
        </p>
      ) : null}
      {loaded && rowCount === 0 && emptyPane === null ? (
        <p className="load-message">No sessions to show.</p>
      ) : null}
      {loaded && rowCount > 0 && filteredRowCount === 0 ? (
        <p className="load-message">No sessions match these filters.</p>
      ) : null}
      <InboxItemList
        groups={itemGroups}
        settled={settled}
        selectedId={selectedId}
        selectedGroupId={selectedGroupId}
        onSelect={onSelect}
        isMobile={isMobile}
        groupByProject={groupByProject}
        onCloseSession={onCloseSession}
        onOpenActions={onOpenActions}
      />
      <Button
        type="button"
        variant="plain"
        className="later-collapsed-row cursor-pointer"
        aria-expanded={laterExpanded}
        onClick={onToggleLater}
      >
        <span>Later</span>
        <span className="later-section-count">{later.length}</span>
        {later.length > 0 ? (
          <span className="later-next-return">
            {nextReturnLabel(later)}{' '}
            <span aria-hidden="true">{laterExpanded ? '▾' : '▸'}</span>
          </span>
        ) : null}
      </Button>
      {laterExpanded && later.length > 0 ? (
        <InboxLaterContent
          sessions={later}
          selectedId={sectionSelectedId}
          selectedGroupId={selectedGroupId}
          onSelect={onSelect}
          isMobile={isMobile}
          groupByProject={groupByProject}
          collapsedGroupIds={collapsedLaterGroupIds}
          onToggleGroup={onToggleLaterGroup}
          onCloseSession={onCloseSession}
          onOpenActions={onOpenActions}
        />
      ) : null}
      <div className="done-collapsed-row">
        <Button
          type="button"
          variant="plain"
          className="done-toggle cursor-pointer"
          aria-expanded={doneExpanded}
          onClick={onToggleDone}
        >
          <span>Done</span>
          <span className="done-section-count">{done.length}</span>
          <span className="done-chevron" aria-hidden="true">
            {doneExpanded ? '▾' : '▸'}
          </span>
        </Button>
        <Button
          type="button"
          variant="plain"
          className="inbox-close-all cursor-pointer"
          disabled={allDone.length === 0}
          onClick={() => {
            onCloseDone(allDone)
          }}
        >
          Close all
        </Button>
      </div>
      {doneExpanded && done.length > 0 ? (
        <section className="session-section done-section" aria-label="Done">
          <InboxSessionList
            sessions={done}
            selectedId={sectionSelectedId}
            onSelect={onSelect}
            isMobile={isMobile}
            groupByProject={groupByProject}
            onCloseSession={onCloseSession}
            onOpenActions={onOpenActions}
          />
        </section>
      ) : null}
      {emptyPane}
    </div>
  )
}
