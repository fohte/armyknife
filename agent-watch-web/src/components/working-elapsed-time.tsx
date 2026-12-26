import { formatElapsedTime } from '#components/format-elapsed-time'
import { useSessionElapsedStartedAt } from '#components/session-elapsed-context'
import { useLiveElapsedOffsetSeconds } from '#use-live-elapsed-offset-seconds'

// How long the turn has run. Only this text is drawn again each second.
export function WorkingElapsedTime({
  elapsedSeconds,
  sessionId,
}: {
  elapsedSeconds: number
  sessionId?: string | undefined
}) {
  const startedAt = useSessionElapsedStartedAt(sessionId)
  if (startedAt === null) return <>{formatElapsedTime(elapsedSeconds)}</>
  return (
    <LiveElapsedTime elapsedSeconds={elapsedSeconds} startedAt={startedAt} />
  )
}

function LiveElapsedTime({
  elapsedSeconds,
  startedAt,
}: {
  elapsedSeconds: number
  startedAt: number
}) {
  const elapsedOffsetSeconds = useLiveElapsedOffsetSeconds(startedAt)
  return <>{formatElapsedTime(elapsedSeconds + elapsedOffsetSeconds)}</>
}
