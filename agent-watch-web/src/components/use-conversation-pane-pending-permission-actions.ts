import { useMemo } from 'react'

import type { PendingPermissionActions } from '#components/permission-card'
import type { useSessionOperations } from '#session-operation-context'

type PendingOperations = ReturnType<
  typeof useSessionOperations
>['pendingOperations']

export function useConversationPanePendingPermissionActions(
  sessionId: string,
  pendingOperations: PendingOperations,
): PendingPermissionActions {
  return useMemo(
    () =>
      pendingOperations.reduce<PendingPermissionActions>(
        (pending, pendingOperation) => {
          const { operation, status } = pendingOperation
          if (operation.sessionId !== sessionId) return pending
          if (operation.type === 'permission') {
            return {
              ...pending,
              [operation.requestId]: {
                action: operation.action,
                status,
                requestId: operation.requestId,
              },
            }
          }
          if (operation.type === 'permission_retry') {
            const requestId = `permission-denied-${String(operation.seq)}`
            return {
              ...pending,
              [requestId]: { action: 'retry', status, requestId },
            }
          }
          if (operation.type === 'permission_dismiss') {
            const requestId = `permission-denied-${String(operation.seq)}`
            return {
              ...pending,
              [requestId]: { action: 'dismiss', status, requestId },
            }
          }
          return pending
        },
        {},
      ),
    [pendingOperations, sessionId],
  )
}
