import '#components/waiting-duration.css'

import { useSessionElapsedStartedAt } from '#components/session-elapsed-context'
import type { Session } from '#types'
import { useLiveElapsedOffsetSeconds } from '#use-live-elapsed-offset-seconds'

export function WaitingDuration({ session }: { session: Session }) {
  const startedAt = useSessionElapsedStartedAt(session.id)
  const seconds =
    session.elapsedSeconds + useLiveElapsedOffsetSeconds(startedAt)
  const minutes = Math.max(1, Math.floor(seconds / 60))
  const duration =
    minutes < 60
      ? `${String(minutes)} 分前から待っています。`
      : `${String(Math.floor(minutes / 60))} 時間前から待っています。`
  return <div className="pending-card-waiting">{duration}</div>
}
