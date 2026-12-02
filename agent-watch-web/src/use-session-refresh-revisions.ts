import { useCallback, useState } from 'react'

import type { Session } from '#types'

export function useSessionRefreshRevisions() {
  const [state, setState] = useState({
    revision: 0,
    sessionRevisions: new Map<string, number>(),
  })
  const recordSessionChanges = useCallback(
    (
      changedSessionIds: readonly string[],
      changedSessions: readonly Session[],
    ) => {
      setState((current) => {
        const revision = current.revision + 1
        const sessionRevisions = new Map(current.sessionRevisions)
        const affectedSessionIds = new Set(changedSessionIds)
        for (const session of changedSessions) {
          for (const ancestorSessionId of session.ancestorSessionIds) {
            affectedSessionIds.add(ancestorSessionId)
          }
        }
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
