import '#components/session-row.css'

import { Hourglass } from 'lucide-react'

import { sessionKindIcon } from '#session-kind-label'
import {
  sessionRowStatusClassName,
  type SessionRowStatusData,
  sessionRowStatusLabel,
} from '#session-row-status'

function statusIcon(session: SessionRowStatusData) {
  if (session.category === 'waiting') {
    return <Hourglass aria-hidden="true" size={14} />
  }
  if (session.category === 'in_progress') {
    return <span className="session-row-status-mark" />
  }
  if (session.category === 'done') return <span aria-hidden="true">✓</span>

  const kind = session.kind ?? 'Stopped'
  const Icon = sessionKindIcon(kind)
  return (
    <Icon
      aria-hidden="true"
      className={`session-row-kind-icon session-row-kind-icon--${kind.toLowerCase()}`}
      size={14}
    />
  )
}

export function SessionStatus({ session }: { session: SessionRowStatusData }) {
  return (
    <span
      className={sessionRowStatusClassName(session)}
      role="img"
      aria-label={sessionRowStatusLabel(session)}
      title={
        session.category === 'in_progress'
          ? 'Working'
          : session.category === 'waiting'
            ? 'Waiting'
            : undefined
      }
    >
      {statusIcon(session)}
    </span>
  )
}
