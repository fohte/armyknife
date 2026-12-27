import '#components/session-row.css'

import { WorkingElapsedTime } from '#components/working-elapsed-time'
import {
  sessionActionStatusLabel,
  sessionRowStatusClassName,
  type SessionRowStatusData,
} from '#session-row-status'

export function SessionStateLabel({
  session,
  showWorkingElapsedTime = false,
}: {
  session: SessionRowStatusData & {
    elapsedSeconds?: number
    id?: string
  }
  showWorkingElapsedTime?: boolean
}) {
  const label = sessionActionStatusLabel(session)
  const isDone = session.category === 'done'
  const isWorking = session.category === 'in_progress' && label === 'Working'
  // A Later session's kind does not describe its current action state.
  const statusSession: SessionRowStatusData =
    session.category === 'later' ? { category: 'later', kind: null } : session

  return (
    <span
      className={`${sessionRowStatusClassName(statusSession)} session-row-status--confirmation`}
    >
      {isDone ? (
        <span aria-hidden="true" className="session-row-status-check">
          ✓
        </span>
      ) : (
        <span aria-hidden="true" className="session-row-status-mark" />
      )}
      <span>
        {label}
        {showWorkingElapsedTime && isWorking ? (
          <>
            {' · '}
            <WorkingElapsedTime
              elapsedSeconds={session.elapsedSeconds ?? 0}
              sessionId={session.id}
            />
          </>
        ) : null}
      </span>
    </span>
  )
}
