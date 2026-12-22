import { useRef } from 'react'

import { reuseEqualValue } from '#components/conversation-message-sharing'
import type { Session, SessionLinkTarget } from '#types'

// Omitting elapsed time keeps timer ticks from invalidating the provider's session-link context.
export function toSessionLinkTarget({
  id,
  task,
  repo,
  title,
  category,
  kind,
  preview,
  isEnded,
  isClosed,
  updatedAt,
}: Session): SessionLinkTarget {
  return {
    id,
    task:
      task === null ? null : { number: task.number, priority: task.priority },
    repo,
    title,
    category,
    kind,
    preview,
    isEnded,
    ...(isClosed === true || (isEnded === true && category === 'done')
      ? { endedAt: updatedAt ?? null }
      : {}),
  }
}

export function useSessionLinkTargets(
  sessions: readonly Session[],
): readonly SessionLinkTarget[] {
  const targetsRef = useRef<readonly SessionLinkTarget[] | null>(null)
  const nextTargets = sessions.map(toSessionLinkTarget)
  targetsRef.current = reuseEqualValue(targetsRef.current, nextTargets)
  return targetsRef.current
}
