import '#components/session-row.css'

import { WorkingElapsedTime } from '#components/working-elapsed-time'
import {
  sessionRowStatusClassName,
  type SessionRowStatusData,
  sessionRowStatusLabel,
} from '#session-row-status'

export function SessionStateLabel({
  session,
  label = sessionRowStatusLabel(session),
  showWorkingElapsedTime = false,
}: {
  session: SessionRowStatusData & {
    elapsedSeconds?: number
    id?: string
  }
  label?: string
  showWorkingElapsedTime?: boolean
}) {
  const isDone = session.category === 'done'
  const isWorking = session.category === 'in_progress' && label === 'Working'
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
