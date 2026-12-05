import type { Dispatch, SetStateAction } from 'react'
import { useEffect } from 'react'

import type { AgentUsage } from '#agent-usage'
import {
  useAsyncActionStarter,
  useOptionalAsyncActionFeedback,
} from '#async-action-feedback'
import type { SessionElapsedStore } from '#components/session-elapsed-context'
import { startSessionFeed } from '#session-feed'
import type { Session } from '#types'
import { useUntilDoneFeedback } from '#use-until-done-feedback'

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
  openSession: (sessionId: string) => void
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
  openSession,
}: UseAppSessionFeedOptions) {
  const startAsyncAction = useAsyncActionStarter((feedbackError) => {
    setError(feedbackError.message)
  })
  const feedback = useOptionalAsyncActionFeedback()
  const onUntilDoneSessions = useUntilDoneFeedback({
    startAsyncAction,
    recordUntilDoneActions: feedback?.recordUntilDoneActions,
    openSession,
  })

  useEffect(
    () =>
      startSessionFeed(
        (response, changedSessionIds, changedSessions, removedSessionIds) => {
          const receivedAt = Date.now()
          onUntilDoneSessions(response.sessions)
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
      onUntilDoneSessions,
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
