import { InboxSessionList } from '#components/inbox-session-list'
import type { Session } from '#types'

export function renderInboxSessionSection({
  title,
  sessions,
  selectedId,
  onSelect,
  isMobile,
  onLater,
  onCloseSession,
  onOpenActions,
  className = '',
  groupByProject = false,
}: {
  title: string
  sessions: readonly Session[]
  selectedId: string | null
  onSelect: (id: string, groupId?: string | null) => void
  isMobile: boolean
  className?: string
  groupByProject?: boolean
  onLater?: ((id: string) => void) | undefined
  onCloseSession?: ((id: string) => void) | undefined
  onOpenActions?: ((session: Session) => void) | undefined
}) {
  return (
    <section className={`session-section ${className}`} aria-label={title}>
      <h2 className="section-heading">
        <span>{title}</span>
        <span className="section-count">{sessions.length}</span>
      </h2>
      {sessions.length > 0 ? (
        <InboxSessionList
          sessions={sessions}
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
  )
}
