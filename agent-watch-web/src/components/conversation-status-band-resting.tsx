import { formatSessionAge } from '#components/format-session-age'
import { formatMessageTime } from '#components/message-time'
import type { Rest } from '#types'
import { usePageClockTime } from '#use-page-clock-time'

export function RestingSummary({ rest }: { rest: Rest }) {
  const nowMs = usePageClockTime()
  // Stays at zero while the rest outlasts its planned end.
  const seconds = Math.max(
    0,
    Math.ceil((Date.parse(rest.until) - nowMs) / 1_000),
  )
  const until = formatMessageTime(rest.until, new Date(nowMs)) ?? ''
  return `Resumes at ${until} · in ${formatSessionAge(seconds)}`
}

export function RestingDescription({ rest }: { rest: Rest }) {
  const now = new Date(usePageClockTime())
  const since = formatMessageTime(rest.since, now) ?? ''
  const until = formatMessageTime(rest.until, now) ?? ''
  return `Resting since ${since}. Resumes at ${until}, or as soon as you send a message.`
}
