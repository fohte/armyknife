import type { Result } from 'neverthrow'
import { useCallback, useEffect, useRef, useState } from 'react'

import type { StartAsyncActionOptions } from '#async-action-feedback'
import {
  getRecentSessionStorage,
  type PaletteItem,
  readRecentSessionIds,
  recordRecentSessionId,
} from '#command-palette-model'
import { getCommandPaletteShortcut } from '#command-palette-shortcut'
import { useSessionConversationCache } from '#components/session-conversation-cache'
import { clearSessionAttachments } from '#components/use-composer-message'
import {
  cancelAllRestarts,
  getRestartAllPreview,
  restartAllSessions,
} from '#restart-all-http'
import type {
  RestartAllDialogState,
  RestartAllEngine,
  RestartAllMode,
} from '#restart-all-types'
import { isLivingDirectChildOf } from '#session-child-state'
import type { HistoryMode, SessionHistoryState } from '#session-history'
import { createSessionNavigationActions } from '#session-navigation-actions'
import {
  type SessionOperation,
  type SessionOperationError,
} from '#session-operations'
import type { Session } from '#types'

type Navigate = (
  update: (current: SessionHistoryState) => SessionHistoryState,
  mode?: HistoryMode,
) => void

type CloseBatch = {
  sessions: readonly Session[]
  keepWorktree: boolean
  resolve: () => void
}

type CommandPaletteControllerOptions = {
  sessions: readonly Session[]
  requestComposerFocus: (sessionId: string) => void
  navigate: Navigate
  navigateToMessage: (sessionId: string, messageId: string) => void
  setError: (error: string | null) => void
  setFocusedProjectName: (project: string | null) => void
  setLaterExpanded: (expanded: boolean) => void
  selectedId: string | null
  selectedSessionExists: boolean
  view: SessionHistoryState['view']
  isMobile: boolean
  conversationOpen: boolean
  runOperation: (
    operation: SessionOperation,
  ) => Promise<Result<unknown, SessionOperationError>>
  startAsyncAction?: (options: StartAsyncActionOptions) => number
  restartAllApi?: {
    getPreview: typeof getRestartAllPreview
    restartSessions: typeof restartAllSessions
    cancelAll: typeof cancelAllRestarts
  }
}

const defaultRestartAllApi = {
  getPreview: getRestartAllPreview,
  restartSessions: restartAllSessions,
  cancelAll: cancelAllRestarts,
}

export function useCommandPaletteController({
  sessions,
  requestComposerFocus,
  navigate,
  navigateToMessage,
  setError,
  setFocusedProjectName,
  setLaterExpanded,
  selectedId,
  selectedSessionExists,
  view,
  isMobile,
  conversationOpen,
  runOperation,
  startAsyncAction,
  restartAllApi: restartAllApiOverride,
}: CommandPaletteControllerOptions) {
  const restartAllApi = restartAllApiOverride ?? defaultRestartAllApi
  const sessionConversationCache = useSessionConversationCache()
  const [isOpen, setIsOpen] = useState(false)
  const [pendingFocusSessionId, setPendingFocusSessionId] = useState<
    string | null
  >(null)
  const [restartAllDialogState, setRestartAllDialogState] =
    useState<RestartAllDialogState | null>(null)
  const [recentSessionIds, setRecentSessionIds] = useState(() =>
    readRecentSessionIds(getRecentSessionStorage()),
  )
  const closeQueue = useRef<CloseBatch[]>([])
  const pendingCloseSessionIds = useRef(new Set<string>())
  const closeBatchInFlight = useRef(false)
  const restartAllOperationGeneration = useRef(0)
  const restartAllOperationInFlight = useRef(false)
  const focusSession = useCallback(
    async (id: string) => {
      setPendingFocusSessionId(id)
      const result = await runOperation({ type: 'focus', sessionId: id })
      setPendingFocusSessionId(null)
      setError(result.isOk() ? null : 'Could not open the session in terminal.')
      setIsOpen(false)
    },
    [runOperation, setError],
  )
  const restartSession = useCallback(
    async (
      sessionId: string,
      mode?: 'immediate' | 'whenIdle',
      reportErrorGlobally = true,
    ) => {
      const result = await runOperation({
        type: 'restart',
        sessionId,
        ...(mode === undefined ? {} : { mode }),
      })
      return result.match(
        () => {
          setError(null)
          return null
        },
        (error) => {
          const message = error.message || 'Could not restart the session.'
          setError(reportErrorGlobally ? message : null)
          return message
        },
      )
    },
    [runOperation, setError],
  )
  const closeDoneSessions = useCallback(
    async (sessionsToClose: readonly Session[], keepWorktree = false) => {
      const seenSessionIds = new Set<string>()
      const newDoneSessions = sessionsToClose.filter((session) => {
        if (
          session.category !== 'done' ||
          (session.todoLaterCount ?? 0) > 0 ||
          sessions.some((candidate) =>
            isLivingDirectChildOf(candidate, session.id),
          ) ||
          pendingCloseSessionIds.current.has(session.id) ||
          seenSessionIds.has(session.id)
        ) {
          return false
        }
        seenSessionIds.add(session.id)
        return true
      })
      if (newDoneSessions.length === 0) return

      for (const session of newDoneSessions) {
        sessionConversationCache?.clearCachedConversation(session.id)
        pendingCloseSessionIds.current.add(session.id)
      }

      let resolveBatch: () => void = () => undefined
      const batchComplete = new Promise<void>((resolve) => {
        resolveBatch = resolve
      })
      closeQueue.current.push({
        sessions: newDoneSessions,
        keepWorktree,
        resolve: resolveBatch,
      })

      if (!closeBatchInFlight.current) {
        closeBatchInFlight.current = true
        while (closeQueue.current.length > 0) {
          const batch = closeQueue.current.shift()
          if (batch === undefined) continue

          let failed = false
          for (const session of batch.sessions) {
            const operation = {
              type: 'close',
              sessionId: session.id,
              keepWorktree: batch.keepWorktree,
            } as const
            const resultPromise = runOperation(operation)
            let firstAttempt = true
            startAsyncAction?.({
              kind: 'close',
              sessionId: session.id,
              sessionTitle: session.title,
              run: async () => {
                const isInitialAttempt = firstAttempt
                firstAttempt = false
                const actionResult = await (isInitialAttempt
                  ? resultPromise
                  : runOperation(operation))
                return actionResult.match(
                  () => {
                    if (!isInitialAttempt) {
                      clearSessionAttachments(session.id)
                      setError(null)
                    }
                    return { status: 'closed' as const }
                  },
                  (error) => {
                    const message =
                      error.message || `Could not close ${session.title}.`
                    return {
                      status: 'closeFailed' as const,
                      error: message,
                      ...(error.checks === undefined
                        ? {}
                        : { checks: error.checks }),
                    }
                  },
                )
              },
              onCloseKeepWorktree: () => {
                void closeDoneSessions([session], true)
              },
              onOpenInTerminal: () => {
                void focusSession(session.id)
              },
            })
            const result = await resultPromise
            if (result.isErr()) {
              failed = true
              break
            }
          }
          for (const session of batch.sessions) {
            pendingCloseSessionIds.current.delete(session.id)
          }
          if (!failed) {
            batch.sessions.forEach(({ id }) => {
              clearSessionAttachments(id)
            })
            if (closeQueue.current.length === 0) {
              setError(null)
            }
          }
          batch.resolve()
        }
        closeBatchInFlight.current = false
      }

      await batchComplete
    },
    [
      sessionConversationCache?.clearCachedConversation,
      runOperation,
      startAsyncAction,
      setError,
      focusSession,
    ],
  )
  const recordRecentSession = useCallback((id: string) => {
    recordRecentSessionId(getRecentSessionStorage(), id)
    setRecentSessionIds(readRecentSessionIds(getRecentSessionStorage()))
  }, [])
  const withRecentSession = useCallback(
    (action: (id: string) => void) => (id: string) => {
      recordRecentSession(id)
      action(id)
    },
    [recordRecentSession],
  )
  const {
    selectSession: selectSessionAction,
    openConversation: openConversationAction,
    openSessionInInbox: openSessionInInboxAction,
    openMessageInInbox: openMessageInInboxAction,
    openTodaySession: openTodaySessionAction,
    toggleToday,
  } = createSessionNavigationActions({
    sessions,
    requestComposerFocus,
    navigate,
    navigateToMessage,
    setLaterExpanded,
    toggleToday: (id, isToday) => {
      void runOperation({ type: 'today', sessionId: id, isToday }).then(
        (result) => {
          setError(result.isOk() ? null : 'Could not update Starred.')
        },
      )
    },
  })
  const openConversation = withRecentSession(openConversationAction)
  const openSessionInInbox = useCallback(
    (id: string, mode?: HistoryMode) => {
      recordRecentSession(id)
      openSessionInInboxAction(id, mode)
    },
    [openSessionInInboxAction, recordRecentSession],
  )
  const openMessageInInbox = useCallback(
    (sessionId: string, messageId: string) => {
      recordRecentSession(sessionId)
      openMessageInInboxAction(sessionId, messageId)
    },
    [openMessageInInboxAction, recordRecentSession],
  )
  const openTodaySession = withRecentSession(openTodaySessionAction)
  useEffect(() => {
    if (
      selectedId !== null &&
      selectedSessionExists &&
      view === 'inbox' &&
      (!isMobile || conversationOpen)
    ) {
      recordRecentSession(selectedId)
    }
  }, [
    conversationOpen,
    isMobile,
    recordRecentSession,
    selectedId,
    selectedSessionExists,
    view,
  ])
  const runCommand = useCallback(
    async (command: Extract<PaletteItem, { type: 'command' }>) => {
      setIsOpen(false)
      if (
        command.id === 'restart-all-now' ||
        command.id === 'restart-all-when-idle'
      ) {
        if (restartAllOperationInFlight.current) return
        restartAllOperationInFlight.current = true
        const generation = ++restartAllOperationGeneration.current
        const mode: RestartAllMode =
          command.id === 'restart-all-now' ? 'immediate' : 'whenIdle'
        setRestartAllDialogState({ kind: 'loading-preview', mode })
        const preview = await restartAllApi.getPreview()
        if (generation !== restartAllOperationGeneration.current) return
        restartAllOperationInFlight.current = false
        preview.match(
          (value) => {
            setRestartAllDialogState({
              kind: 'confirm',
              mode,
              engine: 'all',
              preview: value,
            })
          },
          (error) => {
            setRestartAllDialogState({
              kind: 'error',
              message: error.message || 'Could not check restart targets.',
            })
          },
        )
        return
      }
      if (command.id === 'cancel-all-restarts') {
        if (restartAllOperationInFlight.current) return
        restartAllOperationInFlight.current = true
        const generation = ++restartAllOperationGeneration.current
        setRestartAllDialogState({ kind: 'canceling' })
        const response = await restartAllApi.cancelAll()
        if (generation !== restartAllOperationGeneration.current) return
        restartAllOperationInFlight.current = false
        response.match(
          (value) => {
            setRestartAllDialogState({ kind: 'cancel-result', response: value })
          },
          (error) => {
            setRestartAllDialogState({
              kind: 'error',
              message: error.message || 'Could not cancel scheduled restarts.',
            })
          },
        )
        return
      }
      switch (command.id) {
        case 'switch-board':
          setFocusedProjectName(null)
          navigate((current) => ({ ...current, view: 'board' }))
          return
        case 'close-done': {
          await closeDoneSessions(
            sessions.filter((session) => session.isEnded !== true),
          )
          return
        }
        default:
          return
      }
    },
    [
      closeDoneSessions,
      navigate,
      restartAllOperationInFlight,
      restartAllOperationGeneration,
      restartAllApi,
      sessions,
      setFocusedProjectName,
    ],
  )

  const cancelRestartAllDialog = useCallback(() => {
    restartAllOperationGeneration.current += 1
    restartAllOperationInFlight.current = false
    setRestartAllDialogState(null)
  }, [])

  const changeRestartAllEngine = useCallback(
    async (engine: RestartAllEngine) => {
      if (
        restartAllDialogState?.kind !== 'confirm' ||
        restartAllDialogState.engine === engine ||
        restartAllOperationInFlight.current
      ) {
        return
      }
      restartAllOperationInFlight.current = true
      const generation = ++restartAllOperationGeneration.current
      const { mode } = restartAllDialogState
      setRestartAllDialogState({
        kind: 'confirm',
        mode,
        engine,
        preview: { targets: [], excluded: [], unknown: [] },
        previewLoading: true,
      })
      const preview = await restartAllApi.getPreview(
        engine === 'all' ? undefined : engine,
      )
      if (generation !== restartAllOperationGeneration.current) return
      restartAllOperationInFlight.current = false
      preview.match(
        (value) => {
          setRestartAllDialogState({
            kind: 'confirm',
            mode,
            engine,
            preview: value,
          })
        },
        (error) => {
          setRestartAllDialogState({
            kind: 'error',
            message: error.message || 'Could not check restart targets.',
          })
        },
      )
    },
    [
      restartAllApi,
      restartAllDialogState,
      restartAllOperationInFlight,
      restartAllOperationGeneration,
    ],
  )

  const confirmRestartAll = useCallback(async () => {
    if (restartAllDialogState?.kind !== 'confirm') return
    if (restartAllDialogState.previewLoading === true) return
    if (restartAllOperationInFlight.current) return
    const { mode, engine, preview } = restartAllDialogState
    if (preview.targets.length === 0) return
    restartAllOperationInFlight.current = true
    const generation = ++restartAllOperationGeneration.current
    setRestartAllDialogState({ kind: 'submitting', mode, engine, preview })
    const response = await restartAllApi.restartSessions(
      mode,
      preview.targets.map(({ sessionId }) => sessionId),
    )
    if (generation !== restartAllOperationGeneration.current) return
    restartAllOperationInFlight.current = false
    response.match(
      (value) => {
        setRestartAllDialogState({
          kind: 'restart-result',
          mode,
          preview,
          response: value,
        })
      },
      (error) => {
        setRestartAllDialogState({
          kind: 'error',
          message: error.message || 'Could not restart the sessions.',
        })
      },
    )
  }, [restartAllApi, restartAllDialogState])

  useEffect(() => {
    const { modifier } = getCommandPaletteShortcut(navigator.platform)
    const onKeyDown = (event: KeyboardEvent) => {
      if (event[modifier] && event.key.toLowerCase() === 'k') {
        event.preventDefault()
        setIsOpen(true)
      }
    }
    window.addEventListener('keydown', onKeyDown)
    return () => {
      window.removeEventListener('keydown', onKeyDown)
    }
  }, [])

  return {
    isOpen,
    setIsOpen,
    recentSessionIds,
    openConversation,
    selectSession: selectSessionAction,
    openSessionInInbox,
    openMessageInInbox,
    openTodaySession,
    focusSession,
    restartSession,
    pendingFocusSessionId,
    closeDoneSessions,
    restartAllDialogState,
    cancelRestartAllDialog,
    changeRestartAllEngine,
    confirmRestartAll,
    toggleToday,
    runCommand,
  }
}
