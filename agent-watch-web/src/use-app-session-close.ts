import type { Result } from 'neverthrow'
import { useCallback, useRef } from 'react'

import type {
  SessionOperation,
  SessionOperationError,
} from '#session-operations'
import type { Session } from '#types'
import { useSessionClose } from '#use-session-close'

type UseAppSessionCloseOptions = {
  sessions: readonly Session[]
  runSessionOperation: (
    operation: SessionOperation,
  ) => Promise<Result<unknown, SessionOperationError>>
  closeDoneSessions: (
    sessions: readonly Session[],
    keepWorktree?: boolean,
  ) => Promise<void>
  openInTerminal: (sessionId: string) => Promise<void>
  setError: (error: string | null) => void
}

export function useAppSessionClose({
  sessions,
  runSessionOperation,
  closeDoneSessions,
  openInTerminal,
  setError,
}: UseAppSessionCloseOptions) {
  const sessionsRef = useRef(sessions)
  sessionsRef.current = sessions
  const closeDoneSessionsRef = useRef(closeDoneSessions)
  closeDoneSessionsRef.current = closeDoneSessions

  const closeDoneSession = useCallback(
    (sessionId: string, keepWorktree = false) => {
      const session = sessionsRef.current.find(
        (candidate) => candidate.id === sessionId,
      )
      if (session !== undefined) {
        void closeDoneSessionsRef.current([session], keepWorktree)
      }
    },
    [],
  )

  const sessionClose = useSessionClose({
    sessions,
    runSessionOperation,
    closeDoneSession,
    openInTerminal: (sessionId) => {
      void openInTerminal(sessionId)
    },
    setError,
  })
  return { ...sessionClose, closeDoneSession }
}
