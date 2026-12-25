import { useEffect, useState } from 'react'

import { requestJson } from '#api-requests'
import { isConversationResponse } from '#components/conversation-pane-response'
import { INITIAL_MESSAGE_LIMIT } from '#components/use-conversation-pane-data'
import { countRunningTasks } from '#session-close-copy'
import type { BackgroundTask, Session } from '#types'

export type SessionRunningWork =
  | { status: 'loading' }
  | { status: 'failed' }
  | {
      status: 'loaded'
      tasks: readonly BackgroundTask[]
      // Null keeps the elapsed times still.
      loadedAt: number | null
    }

const LOADING: SessionRunningWork = { status: 'loading' }

export function useSessionCloseRunningWork(session: Session) {
  const count = countRunningTasks(session)
  const isWorking = session.activityStatus === 'working'
  // Without a terminal pane the agent cannot be stopped, so no list says what stops with it.
  const isWanted =
    session.canOpenInTerminal !== false && (count > 0 || isWorking)
  const { backgroundTasks, subagents } = session.runningTaskCounts ?? {}
  const [work, setWork] = useState(LOADING)
  const [attempt, setAttempt] = useState(0)
  // A dropped list must not show up again while the next one is read.
  if (!isWanted && work !== LOADING) setWork(LOADING)

  useEffect(() => {
    if (!isWanted) return
    let isSuperseded = false
    // Only this limit reads just the end of the transcript.
    void requestJson(
      `/api/sessions/${encodeURIComponent(session.id)}/messages?limit=${String(INITIAL_MESSAGE_LIMIT)}`,
      isConversationResponse,
    ).match(
      (conversation) => {
        if (isSuperseded) return
        setWork({
          status: 'loaded',
          tasks: conversation.backgroundTasks,
          loadedAt: Date.now(),
        })
      },
      () => {
        if (!isSuperseded) setWork({ status: 'failed' })
      },
    )
    return () => {
      isSuperseded = true
    }
  }, [session.id, isWanted, backgroundTasks, subagents, isWorking, attempt])

  return {
    runningWork: isWanted ? work : undefined,
    retry: () => {
      setWork(LOADING)
      setAttempt((current) => current + 1)
    },
  }
}
