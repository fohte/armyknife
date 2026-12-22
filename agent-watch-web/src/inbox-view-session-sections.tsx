import { Button } from '@fohte/ui/button'

import { MobileTodoLaterCount } from '#components/mobile-todo-later-count'
import { InboxLaterContent } from '#inbox-later-content'
import { renderInboxSessionSection } from '#inbox-session-section'
import { nextReturnLabel } from '#inbox-view-utils'
import type { Session } from '#types'

type InboxViewSessionSectionsProps = {
  error: string | null
  loaded: boolean
  sessionCount: number
  filteredSessionCount: number
  needsAction: readonly Session[]
  later: readonly Session[]
  laterExpanded: boolean
  laterTodoLaterCount: number
  onToggleLater: () => void
  collapsedLaterGroupIds: ReadonlySet<string>
  onToggleLaterGroup: (groupId: string) => void
  waiting: readonly Session[]
  waitingExpanded: boolean
  visibleWaiting: readonly Session[]
  hiddenWaitingCount: number
  showAllWaiting: boolean
  onToggleWaiting: () => void
  onShowMoreWaiting: () => void
  inProgress: readonly Session[]
  inProgressExpanded: boolean
  visibleInProgress: readonly Session[]
  hiddenInProgressCount: number
  showAllInProgress: boolean
  onToggleInProgress: () => void
  onShowMore: () => void
  todoLaterCount: number
  done: readonly Session[]
  doneExpanded: boolean
  doneTodoLaterCount: number
  allDone: readonly Session[]
  onToggleDone: () => void
  onCloseDone: (sessions: readonly Session[]) => void
  selectedId: string | null
  selectedGroupId: string | null
  onSelect: (id: string, groupId?: string | null) => void
  isMobile: boolean
  onLater?: ((id: string) => void) | undefined
  onCloseSession?: ((id: string) => void) | undefined
  onOpenActions: (session: Session) => void
  groupByProject: boolean
}

export function renderInboxViewSessionSections({
  error,
  loaded,
  sessionCount,
  filteredSessionCount,
  needsAction,
  later,
  laterExpanded,
  laterTodoLaterCount,
  onToggleLater,
  collapsedLaterGroupIds,
  onToggleLaterGroup,
  waiting,
  waitingExpanded,
  visibleWaiting,
  hiddenWaitingCount,
  showAllWaiting,
  onToggleWaiting,
  onShowMoreWaiting,
  inProgress,
  inProgressExpanded,
  visibleInProgress,
  hiddenInProgressCount,
  showAllInProgress,
  onToggleInProgress,
  onShowMore,
  todoLaterCount,
  done,
  doneExpanded,
  doneTodoLaterCount,
  allDone,
  onToggleDone,
  onCloseDone,
  selectedId,
  selectedGroupId,
  onSelect,
  isMobile,
  onLater,
  onCloseSession,
  onOpenActions,
  groupByProject,
}: InboxViewSessionSectionsProps) {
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
      {loaded && sessionCount === 0 ? (
        <p className="load-message">No sessions to show.</p>
      ) : null}
      {loaded && sessionCount > 0 && filteredSessionCount === 0 ? (
        <p className="load-message">No sessions match these filters.</p>
      ) : null}
      {renderInboxSessionSection({
        title: 'Needs action',
        className: 'needs-action-section',
        sessions: needsAction,
        selectedId,
        onSelect,
        isMobile,
        onLater,
        onCloseSession,
        onOpenActions,
        groupByProject,
      })}
      <Button
        type="button"
        variant="plain"
        className="later-collapsed-row cursor-pointer"
        aria-expanded={laterExpanded}
        onClick={onToggleLater}
      >
        <span>◷ Later</span>
        <span className="later-section-count">{later.length}</span>
        {isMobile ? <MobileTodoLaterCount count={laterTodoLaterCount} /> : null}
        {later.length > 0 || isMobile ? (
          <span className="later-next-return">
            {later.length > 0 ? nextReturnLabel(later) : 'Next activity'}
            {isMobile ? (
              <>
                {' '}
                <span className="mobile-collapse-chevron" aria-hidden="true">
                  {laterExpanded ? '⌄' : '›'}
                </span>
              </>
            ) : (
              ` ${laterExpanded ? '▾' : '▸'}`
            )}
          </span>
        ) : null}
      </Button>
      {laterExpanded && later.length > 0 ? (
        <InboxLaterContent
          sessions={later}
          selectedId={selectedId}
          selectedGroupId={selectedGroupId}
          onSelect={onSelect}
          isMobile={isMobile}
          groupByProject={groupByProject}
          collapsedGroupIds={collapsedLaterGroupIds}
          onToggleGroup={onToggleLaterGroup}
          onLater={onLater}
          onCloseSession={onCloseSession}
          onOpenActions={onOpenActions}
        />
      ) : null}
      {isMobile && waiting.length > 0 ? (
        <Button
          type="button"
          variant="plain"
          className="mobile-collapse-row mobile-waiting-row cursor-pointer"
          aria-expanded={waitingExpanded}
          onClick={onToggleWaiting}
        >
          <span>Waiting</span>
          <span className="mobile-collapse-count">{waiting.length}</span>
          <span className="mobile-collapse-chevron" aria-hidden="true">
            {waitingExpanded ? '⌄' : '›'}
          </span>
        </Button>
      ) : null}
      {waiting.length > 0
        ? renderInboxSessionSection({
            title: 'Waiting',
            className: 'waiting-section',
            sessions: visibleWaiting,
            count: waiting.length,
            selectedId,
            onSelect,
            isMobile,
            onLater,
            onCloseSession,
            onOpenActions,
          })
        : null}
      {hiddenWaitingCount > 0 && !isMobile ? (
        <Button
          className="show-more-button cursor-pointer"
          type="button"
          variant="plain"
          aria-expanded={showAllWaiting}
          onClick={onShowMoreWaiting}
        >
          {hiddenWaitingCount} more ▸
        </Button>
      ) : null}
      <Button
        type="button"
        variant="plain"
        className="mobile-collapse-row mobile-in-progress-row cursor-pointer"
        aria-expanded={inProgressExpanded}
        onClick={onToggleInProgress}
      >
        <span>In progress</span>
        <span className="mobile-collapse-count">{inProgress.length}</span>
        <MobileTodoLaterCount count={todoLaterCount} />
        <span className="mobile-collapse-chevron" aria-hidden="true">
          {inProgressExpanded ? '⌄' : '›'}
        </span>
      </Button>
      {renderInboxSessionSection({
        title: 'In progress',
        className: 'in-progress-section',
        sessions: visibleInProgress,
        count: inProgress.length,
        selectedId,
        onSelect,
        isMobile,
        onLater,
        onCloseSession,
        onOpenActions,
        groupByProject,
      })}
      {hiddenInProgressCount > 0 && !isMobile ? (
        <Button
          className="show-more-button cursor-pointer"
          type="button"
          variant="plain"
          aria-expanded={showAllInProgress}
          onClick={onShowMore}
        >
          {hiddenInProgressCount} more ▸
        </Button>
      ) : null}
      <div className="mobile-collapse-row mobile-done-row">
        <Button
          type="button"
          variant="plain"
          className="mobile-done-toggle cursor-pointer"
          aria-expanded={doneExpanded}
          onClick={onToggleDone}
        >
          <span>Done</span>
          <span className="mobile-collapse-count">{done.length}</span>
          <MobileTodoLaterCount count={doneTodoLaterCount} />
          <span className="mobile-collapse-chevron" aria-hidden="true">
            {doneExpanded ? '⌄' : '›'}
          </span>
        </Button>
        <Button
          type="button"
          variant="plain"
          className="mobile-close-all cursor-pointer"
          disabled={allDone.length === 0}
          onClick={() => {
            onCloseDone(allDone)
          }}
        >
          Close all
        </Button>
      </div>
      {renderInboxSessionSection({
        title: 'Done',
        className: 'done-section',
        sessions: isMobile && !doneExpanded ? [] : done,
        selectedId,
        onSelect,
        isMobile,
        onLater,
        onCloseSession,
        onOpenActions,
        onCloseAll: () => {
          onCloseDone(allDone)
        },
        closeAllDisabled: allDone.length === 0,
        groupByProject,
      })}
    </div>
  )
}
