import type { Result } from 'neverthrow'
import { useCallback, useRef, useState } from 'react'

import { type AsyncAction, useAsyncActionStarter } from '#async-action-feedback'
import { useSessionConversationCache } from '#components/session-conversation-cache'
import { clearSessionAttachments } from '#components/use-composer-message'
import { isLivingDirectChildOf } from '#session-child-state'
import type { CloseWorktreeChecks } from '#session-operation-types'
import {
  type SessionOperation,
  type SessionOperationError,
} from '#session-operations'
import type { Session } from '#types'

type UseSessionCloseOptions = {
  sessions: readonly Session[]
  runSessionOperation: (
    operation: SessionOperation,
  ) => Promise<Result<unknown, SessionOperationError>>
  closeDoneSession: (sessionId: string, keepWorktree?: boolean) => void
  openInTerminal: (sessionId: string) => void
  setError: (error: string | null) => void
}

type DiscardConfirmationSnapshot = {
  sourceActionId: number
  sessionId: string
  sessionName: string
  closeChildren: boolean | undefined
  checks: CloseWorktreeChecks
  previousChecks?: CloseWorktreeChecks
}

type ComparedItems = {
  changes: (CloseWorktreeChecks['changes'][number] & { isNew?: boolean })[]
  commits: (CloseWorktreeChecks['commits'][number] & { isNew?: boolean })[]
}

function comparedItems(
  current: Pick<CloseWorktreeChecks, 'path' | 'branch' | 'changes' | 'commits'>,
  previous?: Pick<
    CloseWorktreeChecks,
    'path' | 'branch' | 'changes' | 'commits'
  >,
): ComparedItems {
  const targetChanged =
    previous !== undefined &&
    (previous.path !== current.path || previous.branch !== current.branch)
  const previousChanges = new Set(
    previous?.changes.map(({ status, path }) => `${status}:${path}`) ?? [],
  )
  const previousCommits = new Set(previous?.commits.map(({ sha }) => sha) ?? [])

  return {
    changes: current.changes.map((change) =>
      previous !== undefined &&
      (targetChanged || !previousChanges.has(`${change.status}:${change.path}`))
        ? { ...change, isNew: true }
        : change,
    ),
    commits: current.commits.map((commit) =>
      previous !== undefined &&
      (targetChanged || !previousCommits.has(commit.sha))
        ? { ...commit, isNew: true }
        : commit,
    ),
  }
}

export type SessionDiscardConfirmationState = {
  sessionName: string
  worktrees: {
    sessionId: string
    sessionName: string
    branchName: string | null
    worktreePath: string
    changes: {
      status: CloseWorktreeChecks['changes'][number]['status']
      path: string
      isNew?: boolean
    }[]
    commits: {
      sha: string
      subject: string
      isNew?: boolean
    }[]
  }[]
  reviewAgain: boolean
}

function confirmationView(
  snapshot: DiscardConfirmationSnapshot,
  sessions: readonly Session[],
): SessionDiscardConfirmationState {
  return {
    sessionName: snapshot.sessionName,
    worktrees: (snapshot.checks.worktrees ?? []).map((worktree) => {
      const previous = snapshot.previousChecks?.worktrees?.find(
        (candidate) => candidate.sessionId === worktree.sessionId,
      )
      const { changes, commits } = comparedItems(worktree, previous)
      const session = sessions.find(
        (candidate) => candidate.id === worktree.sessionId,
      )
      return {
        sessionId: worktree.sessionId,
        sessionName: session?.title ?? worktree.sessionId,
        branchName: worktree.branch,
        worktreePath: worktree.path,
        changes,
        commits,
      }
    }),
    reviewAgain: snapshot.previousChecks !== undefined,
  }
}

function discardPayload(checks: CloseWorktreeChecks) {
  return Object.fromEntries(
    (checks.worktrees ?? []).map((worktree) => [
      worktree.sessionId,
      {
        path: worktree.path,
        branch: worktree.branch,
        changes: worktree.changes,
        commits: worktree.commits.map(({ sha }) => sha),
      },
    ]),
  )
}

function newItemSummary(
  confirmed: CloseWorktreeChecks,
  current: CloseWorktreeChecks,
) {
  const changed = (current.worktrees ?? []).map((worktree) =>
    comparedItems(
      worktree,
      confirmed.worktrees?.find(
        (candidate) => candidate.sessionId === worktree.sessionId,
      ),
    ),
  )
  const newFileCount = changed.reduce(
    (count, items) =>
      count + items.changes.filter(({ isNew }) => isNew === true).length,
    0,
  )
  const newCommitCount = changed.reduce(
    (count, items) =>
      count + items.commits.filter(({ isNew }) => isNew === true).length,
    0,
  )
  const items = [
    newFileCount > 0
      ? `${String(newFileCount)} new ${newFileCount === 1 ? 'file' : 'files'}`
      : null,
    newCommitCount > 0
      ? `${String(newCommitCount)} new ${newCommitCount === 1 ? 'commit' : 'commits'}`
      : null,
  ].filter((item) => item !== null)
  return items.length === 0
    ? 'The worktree or branch changed after you confirmed.'
    : `Changed after you confirmed: ${items.join(' and ')}.`
}

function runningProcessSummary(checks: CloseWorktreeChecks | undefined) {
  if (checks === undefined || checks.processes.length === 0) return undefined
  const processes = checks.processes
    .map(({ pid, name }) => `${String(pid)} (${name})`)
    .join(', ')
  return `Running in the worktree: ${processes}. Stop it, then Retry.`
}

export function useSessionClose({
  sessions,
  runSessionOperation,
  closeDoneSession,
  openInTerminal,
  setError,
}: UseSessionCloseOptions) {
  const [confirmationSessionId, setConfirmationSessionId] = useState<
    string | null
  >(null)
  const [discardSnapshot, setDiscardSnapshot] =
    useState<DiscardConfirmationSnapshot | null>(null)
  const sessionsRef = useRef(sessions)
  sessionsRef.current = sessions
  const sessionConversationCache = useSessionConversationCache()
  const startAsyncAction = useAsyncActionStarter((feedbackError) => {
    setError(feedbackError.message)
  })
  const confirmationSession = sessions.find(
    (session) => session.id === confirmationSessionId,
  )
  const confirmationChildren =
    confirmationSession === undefined
      ? []
      : sessions.filter((candidate) =>
          isLivingDirectChildOf(candidate, confirmationSession.id),
        )

  const closeNonDoneSession = useCallback(
    (sessionId: string, keepWorktree: boolean, closeChildren?: boolean) => {
      const session = sessions.find((candidate) => candidate.id === sessionId)
      if (session === undefined) return
      startAsyncAction({
        kind: 'close',
        discardable: !keepWorktree || closeChildren !== false,
        sessionId,
        sessionTitle: session.title,
        run: async () =>
          runSessionOperation({
            type: 'close',
            sessionId,
            keepWorktree,
            stopAndClose: true,
            ...(closeChildren === undefined ? {} : { closeChildren }),
          }).then((result) =>
            result.match(
              () => {
                sessionConversationCache?.clearCachedConversation(sessionId)
                clearSessionAttachments(sessionId)
                setError(null)
                return { status: 'closed' as const }
              },
              (operationError) => {
                return {
                  status: 'closeFailed' as const,
                  error: operationError.message,
                  ...(operationError.checks === undefined
                    ? {}
                    : { checks: operationError.checks }),
                }
              },
            ),
          ),
        onCloseKeepWorktree: () => {
          closeNonDoneSession(sessionId, true, closeChildren)
        },
        onDiscardChanges: (action) => {
          if (
            action.kind !== 'close' ||
            action.checks === undefined ||
            (action.checks.worktrees ?? []).length === 0 ||
            (action.checks.worktrees ?? []).some(
              ({ commitInspectionUnavailable }) => commitInspectionUnavailable,
            )
          ) {
            return
          }
          setDiscardSnapshot({
            sourceActionId: action.id,
            sessionId: action.sessionId,
            sessionName: action.sessionTitle,
            closeChildren,
            checks: action.checks,
          })
        },
        onOpenInTerminal: () => {
          openInTerminal(sessionId)
        },
      })
    },
    [
      startAsyncAction,
      runSessionOperation,
      openInTerminal,
      sessionConversationCache,
      sessions,
      setError,
    ],
  )

  const requestCloseSession = useCallback(
    (sessionId: string) => {
      const session = sessionsRef.current.find(
        (candidate) => candidate.id === sessionId,
      )
      if (session === undefined) return
      const hasLivingChildren = sessionsRef.current.some((candidate) =>
        isLivingDirectChildOf(candidate, session.id),
      )
      if (session.category === 'done' && !hasLivingChildren) {
        closeDoneSession(sessionId)
      } else {
        setConfirmationSessionId(sessionId)
      }
    },
    [closeDoneSession],
  )

  const cancelCloseConfirmation = useCallback(() => {
    setConfirmationSessionId(null)
  }, [])

  const confirmCloseSession = useCallback(
    (sessionId: string, closeChildren: boolean) => {
      setConfirmationSessionId(null)
      closeNonDoneSession(sessionId, false, closeChildren)
    },
    [closeNonDoneSession],
  )

  const cancelDiscardConfirmation = useCallback(() => {
    setDiscardSnapshot(null)
  }, [])

  const confirmDiscardChanges = useCallback(() => {
    if (discardSnapshot === null) return
    const snapshot = discardSnapshot
    setDiscardSnapshot(null)
    startAsyncAction({
      kind: 'discard',
      replacesActionId: snapshot.sourceActionId,
      sessionId: snapshot.sessionId,
      sessionTitle: snapshot.sessionName,
      run: async () =>
        runSessionOperation({
          type: 'close',
          sessionId: snapshot.sessionId,
          keepWorktree: false,
          stopAndClose: true,
          ...(snapshot.closeChildren === undefined
            ? {}
            : { closeChildren: snapshot.closeChildren }),
          discard: discardPayload(snapshot.checks),
        }).then((result) =>
          result.match(
            () => {
              sessionConversationCache?.clearCachedConversation(
                snapshot.sessionId,
              )
              clearSessionAttachments(snapshot.sessionId)
              setError(null)
              return { status: 'closed' as const }
            },
            (operationError) => {
              const checks = operationError.checks
              if (
                operationError.code === 'close_checks_changed' &&
                checks !== undefined &&
                (checks.worktrees ?? []).length > 0 &&
                (checks.worktrees ?? []).every(
                  ({ commitInspectionUnavailable }) =>
                    !commitInspectionUnavailable,
                )
              ) {
                return {
                  status: 'deleteChanged' as const,
                  error: operationError.message,
                  message: newItemSummary(snapshot.checks, checks),
                  checks,
                }
              }
              if (operationError.code === 'worktree_process_guard') {
                const message = runningProcessSummary(checks)
                return {
                  status: 'deleteBlocked' as const,
                  error: operationError.message,
                  message: message ?? operationError.message,
                  ...(checks === undefined ? {} : { checks }),
                }
              }
              return {
                status: 'deleteFailed' as const,
                error: operationError.message,
                ...(checks === undefined ? {} : { checks }),
              }
            },
          ),
        ),
      onCloseKeepWorktree: () => {
        closeNonDoneSession(snapshot.sessionId, true, snapshot.closeChildren)
      },
      onOpenInTerminal: () => {
        openInTerminal(snapshot.sessionId)
      },
      onReviewDiscardAgain: (action: AsyncAction) => {
        if (
          action.kind !== 'discard' ||
          action.checks === undefined ||
          (action.checks.worktrees ?? []).length === 0 ||
          (action.checks.worktrees ?? []).some(
            ({ commitInspectionUnavailable }) => commitInspectionUnavailable,
          )
        ) {
          return
        }
        setDiscardSnapshot({
          sourceActionId: action.id,
          sessionId: action.sessionId,
          sessionName: action.sessionTitle,
          closeChildren: snapshot.closeChildren,
          checks: action.checks,
          previousChecks: snapshot.checks,
        })
      },
    })
  }, [
    closeNonDoneSession,
    discardSnapshot,
    openInTerminal,
    runSessionOperation,
    sessionConversationCache,
    setError,
    startAsyncAction,
  ])

  const discardConfirmation =
    discardSnapshot === null
      ? undefined
      : confirmationView(discardSnapshot, sessionsRef.current)

  return {
    confirmationSession,
    confirmationChildren,
    discardConfirmation,
    requestCloseSession,
    cancelCloseConfirmation,
    confirmCloseSession,
    cancelDiscardConfirmation,
    confirmDiscardChanges,
  }
}
