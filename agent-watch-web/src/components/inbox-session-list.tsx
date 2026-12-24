import '#components/inbox-session-list.css'

import { entriesByProject } from '#entries-by-project'
import { InboxSessionListItem } from '#inbox-session-list-item'
import type { Session } from '#types'

type InboxSessionListProps = {
  sessions: readonly Session[]
  selectedId: string | null
  onSelect: (id: string, groupId?: string | null) => void
  isMobile: boolean
  groupByProject?: boolean
  className?: string
  onLater?: ((id: string) => void) | undefined
  onCloseSession?: ((id: string) => void) | undefined
  onOpenActions?: ((session: Session, closable: boolean) => void) | undefined
}

export function InboxSessionList({
  sessions,
  selectedId,
  onSelect,
  isMobile,
  groupByProject = false,
  className = '',
  onLater,
  onCloseSession,
  onOpenActions,
}: InboxSessionListProps) {
  const renderRows = (items: readonly Session[]) =>
    items.map((session) => (
      <InboxSessionListItem
        key={session.id}
        session={session}
        selectedId={selectedId}
        onSelect={onSelect}
        isMobile={isMobile}
        onLater={onLater}
        onCloseSession={onCloseSession}
        onOpenActions={onOpenActions}
      />
    ))

  if (!groupByProject) {
    return (
      <ul className={`session-list ${className}`}>{renderRows(sessions)}</ul>
    )
  }

  return (
    <div className={`session-project-groups ${className}`}>
      {entriesByProject(sessions, (session) => session.project).map(
        ([project, projectSessions]) => (
          <section className="session-project-group" key={project}>
            <h3 className="inbox-project-heading">{project}</h3>
            <ul className="session-list">{renderRows(projectSessions)}</ul>
          </section>
        ),
      )}
    </div>
  )
}
