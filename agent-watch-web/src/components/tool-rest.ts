import { formatElapsedTime } from '#components/format-elapsed-time'
import { formatMessageTime } from '#components/message-time'
import type { RestPeriod } from '#types'

export function settleRest(
  rest: RestPeriod,
  isTurnRunning: boolean,
): RestPeriod {
  return rest.state === 'resting' && !isTurnRunning
    ? { state: 'cut_off', since: rest.since }
    : rest
}

function restedMs(rest: RestPeriod): number {
  if (rest.state !== 'completed' && rest.state !== 'interrupted') return 0
  return Math.max(0, Date.parse(rest.endedAt) - Date.parse(rest.since))
}

function formatRestLength(ms: number): string {
  const seconds = Math.floor(ms / 1_000)
  return formatElapsedTime(seconds < 60 ? seconds : seconds - (seconds % 60))
}

function formatTime(timestamp: string, now: Date): string {
  return formatMessageTime(timestamp, now) ?? ''
}

// The one phrase that leads the line of a group with rests.
export function describeRests(
  rests: readonly RestPeriod[],
  now: Date,
): string | undefined {
  if (rests.length === 0) return undefined
  const resting = rests.find((rest) => rest.state === 'resting')
  if (resting !== undefined) {
    return `Resting until ${formatTime(resting.until, now)}`
  }
  if (rests.some((rest) => rest.state === 'cut_off')) return 'Rest cut off'
  const total = rests.reduce((sum, rest) => sum + restedMs(rest), 0)
  return `Rested ${formatRestLength(total)}`
}

export function describeRestRow(rest: RestPeriod, now: Date): string {
  const since = formatTime(rest.since, now)
  switch (rest.state) {
    case 'resting':
      return `since ${since} · until ${formatTime(rest.until, now)}`
    case 'completed':
    case 'interrupted':
      return `${formatRestLength(restedMs(rest))} · ${since} to ${formatTime(rest.endedAt, now)}`
    case 'cut_off':
      return `started ${since}, end unknown`
  }
}
