import { formatSessionAge } from '#components/format-session-age'
import { usePageClockTime } from '#use-page-clock-time'

// A separate component so that the ticking clock re-renders only the age.
export function InboxItemAge({
  since,
  className,
}: {
  since: number
  className?: string
}) {
  const nowMs = usePageClockTime(1_000)
  const seconds = Math.max(0, Math.floor((nowMs - since) / 1_000))
  return <span className={className}>{formatSessionAge(seconds)}</span>
}
