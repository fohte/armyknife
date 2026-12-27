import type { Session } from '#types'

// Any other session is closed only after a confirmation.
export function closesWithoutAsking(
  session: Session,
  sessions: readonly Session[],
) {
  return (
    session.category === 'done' &&
    (session.todoLaterCount ?? 0) === 0 &&
    !sessions.some((candidate) => isLivingDirectChildOf(candidate, session.id))
  )
}

export function isLivingDirectChildOf(
  session: Session,
  parentSessionId: string,
) {
  return (
    session.isEnded !== true &&
    session.isArchived !== true &&
    session.ancestorSessionIds.at(-1) === parentSessionId
  )
}
