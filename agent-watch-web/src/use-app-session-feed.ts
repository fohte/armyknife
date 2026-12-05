import type { Dispatch, SetStateAction } from 'react'
import { useEffect } from 'react'

import type { AgentUsage } from '#agent-usage'
import type { SessionElapsedStore } from '#components/session-elapsed-context'
import { startSessionFeed } from '#session-feed'
import type { Session } from '#types'

type UseAppSessionFeedOptions = {
  sessionElapsedStore: SessionElapsedStore
  recordSessionSnapshot: (sessions: readonly Session[]) => void
  recordSessionChanges: (
    sessionIds: readonly string[],
    sessions: readonly Session[],
  ) => void
  setWorkTypeNavLabels: Dispatch<SetStateAction<Record<string, string>>>
  setSessions: Dispatch<SetStateAction<Session[]>>
  setSessionsReceivedAt: Dispatch<SetStateAction<number>>
  setLoaded: Dispatch<SetStateAction<boolean>>
  setError: (error: string | null) => void
  setAvailableVersion: Dispatch<SetStateAction<string | null>>
  onUsage: (usage: AgentUsage) => void
  onUsageError: () => void
  notifyReviewDocumentsChanged: () => void
}

export function useAppSessionFeed({
  sessionElapsedStore,
  recordSessionSnapshot,
  recordSessionChanges,
  setWorkTypeNavLabels,
  setSessions,
  setSessionsReceivedAt,
  setLoaded,
  setError,
  setAvailableVersion,
  onUsage,
  onUsageError,
  notifyReviewDocumentsChanged,
}: UseAppSessionFeedOptions) {
  useEffect(
    () =>
      startSessionFeed(
        (response, changedSessionIds, changedSessions, removedSessionIds) => {
          const receivedAt = Date.now()
          for (const session of changedSessions) {
            sessionElapsedStore.setStartedAt(session.id, receivedAt)
          }
          for (const sessionId of removedSessionIds) {
            sessionElapsedStore.remove(sessionId)
          }
          recordSessionSnapshot(response.sessions)
          setWorkTypeNavLabels(response.workTypeNavLabels ?? {})
          setSessions(
            response.sessions.filter(
              (session) =>
                session.category === 'needs_action' ||
                session.category === 'later' ||
                session.category === 'waiting' ||
                session.category === 'in_progress' ||
                session.category === 'done',
            ),
          )
          recordSessionChanges(changedSessionIds, changedSessions)
          setSessionsReceivedAt(receivedAt)
          setLoaded(true)
        },
        setError,
        {
          onUpdateAvailable: setAvailableVersion,
          onUsage,
          onUsageError,
          onReviewDocumentsChange: notifyReviewDocumentsChanged,
        },
      ),
    [
      onUsage,
      onUsageError,
      notifyReviewDocumentsChanged,
      recordSessionChanges,
      recordSessionSnapshot,
      sessionElapsedStore,
      setAvailableVersion,
      setError,
      setLoaded,
      setSessions,
      setSessionsReceivedAt,
      setWorkTypeNavLabels,
    ],
  )
}
