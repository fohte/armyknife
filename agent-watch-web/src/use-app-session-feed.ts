import type { Dispatch, SetStateAction } from 'react'
import { useEffect } from 'react'

import type { AgentUsage } from '#agent-usage'
import {
  useAsyncActionStarter,
  useOptionalAsyncActionFeedback,
} from '#async-action-feedback'
import type { SessionElapsedStore } from '#components/session-elapsed-context'
import { useCommandActions } from '#components/use-command-actions'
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
  setSessions: Dispatch<SetStateAction<Session[]>>
  setSessionsReceivedAt: Dispatch<SetStateAction<number>>
  setSessionsSnapshotRevision: Dispatch<SetStateAction<number>>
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
  setSessions,
  setSessionsReceivedAt,
  setSessionsSnapshotRevision,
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
  const commandRuns = feedback?.commandRuns
  const { followRunningCommand } = useCommandActions()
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
          setSessionsSnapshotRevision((revision) => revision + 1)
          setLoaded(true)
        },
        setError,
        {
          onUpdateAvailable: setAvailableVersion,
          onUsage,
          onUsageError,
          onReviewDocumentsChange: notifyReviewDocumentsChanged,
          onCommandRuns: (runs) => {
            commandRuns?.receive(runs, followRunningCommand)
          },
        },
      ),
    [
      commandRuns,
      followRunningCommand,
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
      setSessionsSnapshotRevision,
    ],
  )
}
