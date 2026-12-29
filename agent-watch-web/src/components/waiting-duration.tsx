import '#components/waiting-duration.css'

import { formatSessionAge } from '#components/format-session-age'
import { useSessionElapsedStartedAt } from '#components/session-elapsed-context'
import type { Session } from '#types'
import { useLiveElapsedOffsetSeconds } from '#use-live-elapsed-offset-seconds'

export function WaitingDuration({ session }: { session: Session }) {
  const startedAt = useSessionElapsedStartedAt(session.id)
  const seconds =
    session.elapsedSeconds + useLiveElapsedOffsetSeconds(startedAt)
  const duration = `Waiting for ${formatSessionAge(Math.max(60, seconds))}`
  return <div className="pending-card-waiting">{duration}</div>
}
