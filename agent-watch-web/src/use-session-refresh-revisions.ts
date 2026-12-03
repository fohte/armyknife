import { useCallback, useRef, useState } from 'react'

import type { Session } from '#types'

export function useSessionRefreshRevisions() {
  const sessionAncestors = useRef(new Map<string, readonly string[]>())
  const pendingCardRevisions = useRef(new Map<string, string | undefined>())
  const sessionTitles = useRef(new Map<string, string>())
  const [state, setState] = useState({
    revision: 0,
    sessionRevisions: new Map<string, number>(),
  })
  const recordSessionChanges = useCallback(
    (
      changedSessionIds: readonly string[],
      changedSessions: readonly Session[],
    ) => {
      const affectedSessionIds = new Set(changedSessionIds)
      const changedSessionIdsSet = new Set<string>()
      for (const session of changedSessions) {
        changedSessionIdsSet.add(session.id)
        const previousAncestors = sessionAncestors.current.get(session.id)
        const previousPendingCardRevision = pendingCardRevisions.current.get(
          session.id,
        )
        const previousTitle = sessionTitles.current.get(session.id)
        const pendingCardsChanged =
          previousPendingCardRevision !== session.pendingCardRevision
        const titleChanged =
          previousTitle !== undefined && previousTitle !== session.title
        const ancestorsChanged =
          previousAncestors !== undefined &&
          (previousAncestors.length !== session.ancestorSessionIds.length ||
            previousAncestors.some(
              (ancestorId, index) =>
                ancestorId !== session.ancestorSessionIds[index],
            ))
        const pendingCardsExist =
          previousPendingCardRevision !== undefined ||
          session.pendingCardRevision !== undefined
        sessionAncestors.current.set(session.id, session.ancestorSessionIds)
        if (
          pendingCardsChanged ||
          (pendingCardsExist && (ancestorsChanged || titleChanged))
        ) {
          for (const ancestorSessionId of previousAncestors ?? []) {
            affectedSessionIds.add(ancestorSessionId)
          }
          for (const ancestorSessionId of session.ancestorSessionIds) {
            affectedSessionIds.add(ancestorSessionId)
          }
        }
        pendingCardRevisions.current.set(
          session.id,
          session.pendingCardRevision,
        )
        sessionTitles.current.set(session.id, session.title)
      }
      for (const sessionId of changedSessionIds) {
        if (changedSessionIdsSet.has(sessionId)) continue
        if (pendingCardRevisions.current.get(sessionId) !== undefined) {
          for (const ancestorSessionId of sessionAncestors.current.get(
            sessionId,
          ) ?? []) {
            affectedSessionIds.add(ancestorSessionId)
          }
        }
        sessionAncestors.current.delete(sessionId)
        pendingCardRevisions.current.delete(sessionId)
        sessionTitles.current.delete(sessionId)
      }

      setState((current) => {
        const revision = current.revision + 1
        const sessionRevisions = new Map(current.sessionRevisions)
        for (const sessionId of affectedSessionIds) {
          sessionRevisions.set(sessionId, revision)
        }
        return { revision, sessionRevisions }
      })
    },
    [],
  )

  return { sessionRevisions: state.sessionRevisions, recordSessionChanges }
}
