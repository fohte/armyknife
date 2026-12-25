import type { Result } from 'neverthrow'
import type { Dispatch, SetStateAction } from 'react'
import { useCallback, useEffect, useRef, useState } from 'react'

import { useOptionalAsyncActionFeedback } from '#async-action-feedback'
import type { SavedWait } from '#components/wait-condition-text'
import { getLaterPresetTimes } from '#session-actions'
import type { HistoryMode, SessionHistoryState } from '#session-history'
import type { LaterPreset, LaterPresetTimes } from '#session-navigation'
import type {
  SessionOperation,
  SessionOperationError,
} from '#session-operations'
import type { Session } from '#types'

type Navigate = (
  update: (current: SessionHistoryState) => SessionHistoryState,
  mode?: HistoryMode,
) => void

type UseLaterSessionActionsOptions = {
  isMobile: boolean
  sessions: readonly Session[]
  navigableSessions: readonly Session[]
  pendingOperations: readonly { operation: SessionOperation }[]
  navigate: Navigate
  openSession: (sessionId: string) => void
  runSessionOperation: (
    operation: SessionOperation,
  ) => Promise<Result<unknown, SessionOperationError>>
  setError: Dispatch<SetStateAction<string | null>>
  setLaterExpanded: Dispatch<SetStateAction<boolean>>
}

export function useLaterSessionActions({
  isMobile,
  sessions,
  navigableSessions,
  pendingOperations,
  navigate,
  openSession,
  runSessionOperation,
  setError,
  setLaterExpanded,
}: UseLaterSessionActionsOptions) {
  const [laterSessionId, setLaterSessionId] = useState<string | null>(null)
  const [waitPaletteOpen, setWaitPaletteOpen] = useState(false)
  const [waitPaletteSubmissionError, setWaitPaletteSubmissionError] = useState<
    string | null
  >(null)
  const [laterTimes, setLaterTimes] = useState<LaterPresetTimes | null>(null)
  const [laterTimesError, setLaterTimesError] = useState(false)
  const laterSubmissionInFlight = useRef(false)
  const [laterSubmissionPending, setLaterSubmissionPending] = useState(false)
  const laterRequestId = useRef(0)
  // Read through a ref: `openLater` reaches every memoized inbox row, which a new
  // function on each list update would render again.
  const sessionsRef = useRef(sessions)
  sessionsRef.current = sessions
  const recordUntilDoneActions =
    useOptionalAsyncActionFeedback()?.recordUntilDoneActions

  const openLater = useCallback(
    (id: string) => {
      // Only a listed session has Later, so nothing is fetched for another.
      if (!sessionsRef.current.some((session) => session.id === id)) return
      const requestId = ++laterRequestId.current
      setLaterTimes(null)
      setLaterTimesError(false)
      setLaterSessionId(id)
      setWaitPaletteOpen(false)
      setWaitPaletteSubmissionError(null)
      setError(null)
      void getLaterPresetTimes().match(
        (times) => {
          if (requestId === laterRequestId.current) {
            setLaterTimes(times)
          }
        },
        () => {
          if (requestId === laterRequestId.current) {
            setLaterTimesError(true)
            setError('Could not load Later return times.')
          }
        },
      )
    },
    [setError],
  )

  const closeLater = useCallback(() => {
    laterRequestId.current += 1
    setLaterSessionId(null)
    setWaitPaletteOpen(false)
    setWaitPaletteSubmissionError(null)
  }, [])

  const openWaitPalette = useCallback((sessionId: string) => {
    setLaterSessionId(sessionId)
    setWaitPaletteOpen(true)
    setWaitPaletteSubmissionError(null)
  }, [])

  const closeWaitPalette = useCallback(() => {
    setWaitPaletteOpen(false)
  }, [])

  const beginLaterMutation = useCallback(() => {
    if (laterSubmissionInFlight.current) return false
    laterSubmissionInFlight.current = true
    setLaterSubmissionPending(true)
    return true
  }, [])

  const finishLaterMutation = useCallback(() => {
    laterSubmissionInFlight.current = false
    setLaterSubmissionPending(false)
  }, [])

  const returnToInbox = useCallback(
    (movedSessionId: string) => {
      setLaterExpanded(false)
      navigate(
        (current) => ({
          ...current,
          selectedId:
            navigableSessions.find(
              (session) =>
                session.id !== movedSessionId && session.category !== 'later',
            )?.id ?? null,
          conversationOpen: false,
        }),
        'push',
      )
    },
    [navigableSessions, navigate, setLaterExpanded],
  )

  const submitLater = useCallback(
    (sessionId: string, preset: LaterPreset) => {
      const expectedDeadline = laterTimes?.[preset].deadline
      if (expectedDeadline === undefined || !beginLaterMutation()) return

      void runSessionOperation({
        type: 'later',
        sessionId,
        preset,
        expectedDeadline,
      }).then((result) => {
        result.match(
          () => {
            finishLaterMutation()
            closeLater()
            if (isMobile) returnToInbox(sessionId)
            setError(null)
          },
          () => {
            finishLaterMutation()
            openLater(sessionId)
            setError('Could not move the session to Later.')
          },
        )
      })
    },
    [
      beginLaterMutation,
      closeLater,
      finishLaterMutation,
      isMobile,
      laterTimes,
      openLater,
      returnToInbox,
      runSessionOperation,
      setError,
    ],
  )

  const submitBackNow = useCallback(
    (sessionId: string) => {
      if (!beginLaterMutation()) return
      void runSessionOperation({ type: 'back_now', sessionId }).then(
        (result) => {
          result.match(
            () => {
              finishLaterMutation()
              closeLater()
              setError(null)
            },
            () => {
              finishLaterMutation()
              setError('Could not return the session now.')
            },
          )
        },
      )
    },
    [
      beginLaterMutation,
      closeLater,
      finishLaterMutation,
      runSessionOperation,
      setError,
    ],
  )

  const submitWaitForTargets = useCallback(
    (targets: readonly string[], saved: SavedWait) => {
      if (laterSessionId === null) return
      const uniqueTargets = [
        ...new Set(targets.map((target) => target.trim()).filter(Boolean)),
      ]
      const [firstTarget, ...remainingTargets] = uniqueTargets
      if (firstTarget === undefined || !beginLaterMutation()) return
      const nonEmptyTargets: [string, ...string[]] = [
        firstTarget,
        ...remainingTargets,
      ]

      void runSessionOperation({
        type: 'later_until_done',
        sessionId: laterSessionId,
        targets: nonEmptyTargets,
      }).then((result) => {
        result.match(
          () => {
            recordUntilDoneActions?.(
              [
                {
                  kind: 'until_done',
                  status: 'untilDoneSet',
                  sessionId: laterSessionId,
                  sessionTitle:
                    sessionsRef.current.find(({ id }) => id === laterSessionId)
                      ?.title ?? '',
                  sessionLabel: saved.sessions,
                  untilDoneTarget: saved.conditions,
                  createdAt: Date.now(),
                  onOpenSession: () => {
                    openSession(laterSessionId)
                  },
                },
              ],
              { showToast: true },
            )
            finishLaterMutation()
            closeLater()
            if (isMobile) returnToInbox(laterSessionId)
            setError(null)
          },
          () => {
            finishLaterMutation()
            setWaitPaletteSubmissionError('Could not save the wait conditions.')
            setError('Could not save the wait conditions.')
          },
        )
      })
    },
    [
      beginLaterMutation,
      closeLater,
      finishLaterMutation,
      isMobile,
      laterSessionId,
      openSession,
      recordUntilDoneActions,
      returnToInbox,
      runSessionOperation,
      setError,
      setWaitPaletteSubmissionError,
    ],
  )

  useEffect(() => {
    if (
      laterSessionId !== null &&
      !sessions.some((session) => session.id === laterSessionId)
    ) {
      closeLater()
    }
  }, [closeLater, laterSessionId, sessions])

  const laterMutationPending =
    laterSubmissionPending ||
    pendingOperations.some(
      ({ operation }) =>
        operation.sessionId === laterSessionId &&
        (operation.type === 'later' ||
          operation.type === 'later_until_done' ||
          operation.type === 'back_now'),
    )

  return {
    laterSessionId,
    waitPaletteOpen,
    laterTimes,
    laterTimesError,
    laterSubmissionInFlight,
    laterMutationPending,
    waitPaletteSubmissionError,
    openLater,
    closeLater,
    openWaitPalette,
    closeWaitPalette,
    submitLater,
    submitWaitForTargets,
    submitBackNow,
  }
}
