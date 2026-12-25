import type { Result } from 'neverthrow'
import {
  createContext,
  useCallback,
  useContext,
  useEffect,
  useRef,
  useState,
  useTransition,
} from 'react'

import {
  requiresStateConfirmation,
  type SessionOperation,
  type SessionOperationError,
  sessionOperationKey,
  submitSessionOperation,
} from '#session-operations'
import { countItemInputs, markItemInputsSent } from '#use-typing-in-item'

type RunOptions = {
  optimisticDispatchers?: readonly ((operation: SessionOperation) => void)[]
  refresh?: (result: unknown, operation: SessionOperation) => Promise<void>
}

type PendingSessionOperation = {
  id: number
  operation: SessionOperation
  status: 'sending' | 'sent'
}

type ConfirmationTimeout = {
  key: string
  timeout: ReturnType<typeof setTimeout>
}

type SessionOperationContextValue = {
  // How many operations that answer or end a wait have succeeded, per session.
  succeededCounts: ReadonlyMap<string, number>
  pendingOperations: readonly PendingSessionOperation[]
  run: (
    operation: SessionOperation,
    options?: RunOptions,
  ) => Promise<Result<unknown, SessionOperationError>>
  confirm: (operation: SessionOperation) => void
}

const STATE_CONFIRMATION_TIMEOUT_MS = 10_000

// The operations after which what a session waited for is expected to go.
const SETTLING_OPERATIONS: ReadonlySet<SessionOperation['type']> = new Set([
  'answer',
  'permission',
  'proposal_answer',
  'todo_resolve',
  'message',
  'close',
  'later',
  'later_until_done',
])

const SessionOperationContext =
  createContext<SessionOperationContextValue | null>(null)

function useOperationRunner(): SessionOperationContextValue {
  const [pendingOperations, setPendingOperations] = useState<
    PendingSessionOperation[]
  >([])
  const [succeededCounts, setSucceededCounts] = useState<
    ReadonlyMap<string, number>
  >(() => new Map())
  const confirmationTimeouts = useRef(new Map<number, ConfirmationTimeout>())
  const nextPendingOperationId = useRef(0)
  const [, startOperationTransition] = useTransition()
  const clearConfirmationTimeout = useCallback((key: string) => {
    confirmationTimeouts.current.forEach(({ key: pendingKey, timeout }, id) => {
      if (pendingKey !== key) return
      clearTimeout(timeout)
      confirmationTimeouts.current.delete(id)
    })
  }, [])
  const confirm = useCallback(
    (operation: SessionOperation) => {
      const key = sessionOperationKey(operation)
      clearConfirmationTimeout(key)
      setPendingOperations((current) =>
        current.filter(
          (pending) => sessionOperationKey(pending.operation) !== key,
        ),
      )
    },
    [clearConfirmationTimeout],
  )
  const expireUnconfirmedOperation = useCallback(
    (operation: SessionOperation, pendingOperationId: number) => {
      const key = sessionOperationKey(operation)
      const timeout = setTimeout(() => {
        confirmationTimeouts.current.delete(pendingOperationId)
        setPendingOperations((current) =>
          current.filter((pending) => pending.id !== pendingOperationId),
        )
      }, STATE_CONFIRMATION_TIMEOUT_MS)
      confirmationTimeouts.current.set(pendingOperationId, { key, timeout })
    },
    [],
  )
  useEffect(
    () => () => {
      confirmationTimeouts.current.forEach(({ timeout }) => {
        clearTimeout(timeout)
      })
      confirmationTimeouts.current.clear()
    },
    [],
  )
  const run = useCallback<SessionOperationContextValue['run']>(
    async (operation, options = {}) => {
      const key = sessionOperationKey(operation)
      const pendingOperationId = nextPendingOperationId.current
      nextPendingOperationId.current += 1
      setPendingOperations((current) => [
        ...current,
        { id: pendingOperationId, operation, status: 'sending' },
      ])
      startOperationTransition(() => {
        options.optimisticDispatchers?.forEach((dispatch) => {
          dispatch(operation)
        })
      })
      const sentInputs = countItemInputs()
      const result = await submitSessionOperation(operation)
      if (result.isErr()) {
        clearConfirmationTimeout(key)
        const failedMessageCountBefore =
          operation.type === 'message'
            ? operation.messageCountBefore
            : undefined
        setPendingOperations((current) =>
          current
            .filter((pending) => sessionOperationKey(pending.operation) !== key)
            .map((pending) => {
              const pendingOperation = pending.operation
              if (
                failedMessageCountBefore === undefined ||
                pendingOperation.type !== 'message' ||
                pendingOperation.sessionId !== operation.sessionId ||
                pendingOperation.messageCountBefore === undefined ||
                pendingOperation.messageCountBefore <= failedMessageCountBefore
              ) {
                return pending
              }
              return {
                ...pending,
                operation: {
                  ...pendingOperation,
                  messageCountBefore: pendingOperation.messageCountBefore - 1,
                },
              }
            }),
        )
        return result
      }
      if (SETTLING_OPERATIONS.has(operation.type)) {
        markItemInputsSent(sentInputs)
        setSucceededCounts((current) =>
          new Map(current).set(
            operation.sessionId,
            (current.get(operation.sessionId) ?? 0) + 1,
          ),
        )
      }
      const confirmedOperation =
        operation.type === 'message' &&
        isRecord(result.value) &&
        typeof result.value['queuedPromptId'] === 'string'
          ? {
              ...operation,
              queuedPromptId: result.value['queuedPromptId'],
            }
          : operation
      setPendingOperations((current) =>
        current.map((pending) =>
          pending.id !== pendingOperationId
            ? pending
            : {
                ...pending,
                operation:
                  pending.operation.type === 'message' &&
                  confirmedOperation.type === 'message'
                    ? confirmedOperation.queuedPromptId === undefined
                      ? pending.operation
                      : {
                          ...pending.operation,
                          queuedPromptId: confirmedOperation.queuedPromptId,
                        }
                    : confirmedOperation,
                status: 'sent',
              },
        ),
      )
      if (
        requiresStateConfirmation(confirmedOperation) &&
        confirmedOperation.type !== 'message'
      ) {
        expireUnconfirmedOperation(confirmedOperation, pendingOperationId)
      }
      if (options.refresh !== undefined) {
        const clearPending = () => {
          if (!requiresStateConfirmation(confirmedOperation)) {
            confirm(confirmedOperation)
          }
        }
        void options
          .refresh(result.value, confirmedOperation)
          .then(clearPending, clearPending)
      } else if (!requiresStateConfirmation(confirmedOperation)) {
        confirm(confirmedOperation)
      }
      return result
    },
    [clearConfirmationTimeout, confirm, expireUnconfirmedOperation],
  )
  return { pendingOperations, succeededCounts, run, confirm }
}

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === 'object' && value !== null
}

export function SessionOperationProvider({
  children,
}: {
  children: React.ReactNode
}) {
  const value = useOperationRunner()
  return (
    <SessionOperationContext.Provider value={value}>
      {children}
    </SessionOperationContext.Provider>
  )
}

export function useSessionOperations() {
  const context = useContext(SessionOperationContext)
  const local = useOperationRunner()
  return context ?? local
}
