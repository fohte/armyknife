import type { Session } from '#types'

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
