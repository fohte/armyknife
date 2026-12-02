import { useCallback, useRef, useState } from 'react'

import type { Session } from '#types'

export function useSessionRefreshRevisions() {
  const sessionAncestors = useRef(new Map<string, readonly string[]>())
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
        sessionAncestors.current.set(session.id, session.ancestorSessionIds)
        for (const ancestorSessionId of session.ancestorSessionIds) {
          affectedSessionIds.add(ancestorSessionId)
        }
      }
      for (const sessionId of changedSessionIds) {
        if (changedSessionIdsSet.has(sessionId)) continue
        for (const ancestorSessionId of sessionAncestors.current.get(
          sessionId,
        ) ?? []) {
          affectedSessionIds.add(ancestorSessionId)
        }
        sessionAncestors.current.delete(sessionId)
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
