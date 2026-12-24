import '#components/inbox-empty-pane.css'

import { SessionAge } from '#components/session-row'
import { SessionStatus } from '#components/session-status'
import { navStarredSessions } from '#nav-session-tree'
import type { Session } from '#types'

// Shown while no item waits: beside the list on a desktop, under it on a phone.
export function InboxEmptyPane({
  sessions,
  onSelectSession,
}: {
  sessions: readonly Session[]
  onSelectSession: (id: string) => void
}) {
  const starred = navStarredSessions(sessions, undefined)
  return (
    <section className="inbox-empty-pane" aria-label="Starred">
      <p className="inbox-empty-message">Nothing is waiting for you.</p>
      {starred.length === 0 ? null : (
        <>
          <h2 className="inbox-empty-heading">Starred</h2>
          {starred.map((session) => (
            <button
              key={session.id}
              type="button"
              className="inbox-empty-row"
              onClick={() => {
                onSelectSession(session.id)
              }}
            >
              <span className="inbox-empty-row-line">
                <SessionStatus session={session} />
                <strong className="inbox-empty-row-title">
                  {session.title}
                </strong>
                <SessionAge
                  elapsedSeconds={session.elapsedSeconds}
                  sessionId={session.id}
                />
              </span>
              {session.preview === null || session.preview === '' ? null : (
                <span className="inbox-empty-row-preview">
                  {session.preview}
                </span>
              )}
            </button>
          ))}
        </>
      )}
    </section>
  )
}
