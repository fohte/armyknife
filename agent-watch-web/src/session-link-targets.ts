import { useRef } from 'react'

import { reuseEqualValue } from '#components/conversation-message-sharing'
import type { Session, SessionLinkTarget } from '#types'

const targetsBySession = new WeakMap<Session, SessionLinkTarget>()

// Omitting elapsed time keeps timer ticks from invalidating the provider's session-link context.
export function toSessionLinkTarget(session: Session): SessionLinkTarget {
  const cached = targetsBySession.get(session)
  if (cached !== undefined) return cached

  const {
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
  } = session
  const target: SessionLinkTarget = {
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
  targetsBySession.set(session, target)
  return target
}

export function useSessionLinkTargets(
  sessions: readonly Session[],
): readonly SessionLinkTarget[] {
  const targetsRef = useRef<readonly SessionLinkTarget[] | null>(null)
  const nextTargets = sessions.map(toSessionLinkTarget)
  targetsRef.current = reuseEqualValue(targetsRef.current, nextTargets)
  return targetsRef.current
}
