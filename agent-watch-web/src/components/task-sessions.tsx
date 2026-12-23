import '#components/task-sessions.css'

import { useContext } from 'react'

import { formatCompactAge } from '#components/format-compact-age'
import { useCurrentSessionLinkTargets } from '#components/markdown-session-links'
import { ReferenceIcon } from '#components/reference-icon'
import {
  closedSessionState,
  sessionReferenceState,
  shortSessionId,
} from '#components/session-reference-state'
import { useReference } from '#reference-store'
import { ReferencedItemsContext } from '#referenced-items'
import { toSessionLinkTarget } from '#session-link-targets'
import type { Session, SessionLinkTarget } from '#types'

const SHOWN_SESSIONS = 5

type Row = {
  session: Session
  // From the session list, which is newer than the lookup, or else from the
  // lookup.
  target: SessionLinkTarget
  closed: boolean
  updatedAt: number
}

// Open sessions first, then the most recently updated.
function toRows(
  sessions: readonly Session[],
  currentTargets: ReadonlyMap<string, SessionLinkTarget>,
): Row[] {
  return sessions
    .map((session) => {
      const target =
        currentTargets.get(session.id.toLowerCase()) ??
        toSessionLinkTarget(session)
      return {
        session,
        target,
        closed: target.endedAt !== undefined,
        updatedAt: Date.parse(session.updatedAt ?? '') || 0,
      }
    })
    .sort(
      (a, b) =>
        Number(a.closed) - Number(b.closed) || b.updatedAt - a.updatedAt,
    )
}

function SessionRow({ row: { session, target, closed } }: { row: Row }) {
  const state = closed ? closedSessionState : sessionReferenceState(target)
  const title = target.title ?? ''
  return (
    <li data-closed={closed ? 'true' : undefined}>
      <ReferenceIcon
        path={state.icon}
        color={state.color}
        label={state.label}
      />
      <span
        className="task-sessions-name"
        data-untitled={title === '' ? 'true' : undefined}
      >
        {title === '' ? shortSessionId(session.id) : title}
      </span>
      <span className="task-sessions-age">
        {session.updatedAt === undefined
          ? null
          : formatCompactAge(session.updatedAt)}
      </span>
    </li>
  )
}

function SessionList({ sessions }: { sessions: readonly Session[] }) {
  const rows = toRows(sessions, useCurrentSessionLinkTargets())
  if (rows.length === 0) {
    return (
      <div className="task-sessions-message" role="status">
        No open or recently closed sessions
      </div>
    )
  }
  const rest = rows.slice(SHOWN_SESSIONS)
  return (
    <>
      <ul>
        {rows.slice(0, SHOWN_SESSIONS).map((row) => (
          <SessionRow key={row.session.id} row={row} />
        ))}
      </ul>
      {rest.length === 0 ? null : (
        <div className="task-sessions-more">
          {String(rest.length)} more
          {rest.every((row) => row.closed) ? ', all closed' : ''}
        </div>
      )}
    </>
  )
}

export function TaskSessions({ number }: { number: number }) {
  const items = useContext(ReferencedItemsContext)
  const lookup = useReference(items?.taskSessions, String(number))
  return (
    <section className="task-sessions" aria-label="Sessions">
      <div className="task-sessions-heading">Sessions</div>
      {lookup === undefined || lookup.status === 'loading' ? (
        <div
          className="task-sessions-loading"
          role="status"
          aria-label="Loading sessions"
        >
          <span />
        </div>
      ) : lookup.status === 'found' ? (
        <SessionList sessions={lookup.value.sessions} />
      ) : (
        <div className="task-sessions-message" role="status">
          Could not load the sessions
        </div>
      )}
    </section>
  )
}
