import { Button } from '@fohte/ui/button'

import { InboxSessionList } from '#components/inbox-session-list'
import { InboxLaterContent } from '#inbox-later-content'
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
      <section
        className="session-section needs-action-section"
        aria-label="Needs action"
      >
        <h2 className="section-heading">
          <span>Needs action</span>
          <span className="section-count">{needsAction.length}</span>
        </h2>
        {needsAction.length > 0 ? (
          <InboxSessionList
            sessions={needsAction}
            selectedId={selectedId}
            onSelect={onSelect}
            isMobile={isMobile}
            groupByProject={groupByProject}
            onLater={onLater}
            onCloseSession={onCloseSession}
            onOpenActions={onOpenActions}
          />
        ) : null}
      </section>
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
            selectedId={selectedId}
            onSelect={onSelect}
            isMobile={isMobile}
            groupByProject={groupByProject}
            onLater={onLater}
            onCloseSession={onCloseSession}
            onOpenActions={onOpenActions}
          />
        </section>
      ) : null}
    </div>
  )
}
