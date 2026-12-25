import type { ComponentProps } from 'react'

import { SessionCloseConfirmation } from '#components/session-close-confirmation'
import { SessionDiscardConfirmation } from '#components/session-discard-confirmation'
import type { Session } from '#types'
import type { SessionDiscardConfirmationState } from '#use-session-close'
import { useSessionCloseRunningWork } from '#use-session-close-running-work'

function SessionCloseConfirmationWithRunningWork(
  props: ComponentProps<typeof SessionCloseConfirmation>,
) {
  const { runningWork, retry } = useSessionCloseRunningWork(props.session)
  return (
    <SessionCloseConfirmation
      {...props}
      onRetry={retry}
      runningWork={runningWork}
    />
  )
}

export function AppWorkspaceSessionConfirmations({
  isMobile,
  closeConfirmationSession,
  closeConfirmationChildren,
  discardConfirmation,
  onCancelClose,
  onConfirmClose,
  onCancelDiscard,
  onConfirmDiscard,
}: {
  isMobile: boolean
  closeConfirmationSession: Session | undefined
  closeConfirmationChildren: readonly Session[]
  discardConfirmation: SessionDiscardConfirmationState | undefined
  onCancelClose: () => void
  onConfirmClose: (sessionId: string, closeChildren: boolean) => void
  onCancelDiscard: () => void
  onConfirmDiscard: () => void
}) {
  return (
    <>
      {closeConfirmationSession === undefined ? null : (
        <SessionCloseConfirmationWithRunningWork
          key={closeConfirmationSession.id}
          session={closeConfirmationSession}
          children={closeConfirmationChildren}
          mobile={isMobile}
          onCancel={onCancelClose}
          onConfirm={(closeChildren) => {
            onConfirmClose(closeConfirmationSession.id, closeChildren)
          }}
        />
      )}
      {discardConfirmation === undefined ? null : (
        <SessionDiscardConfirmation
          sessionName={discardConfirmation.sessionName}
          worktrees={discardConfirmation.worktrees}
          reviewAgain={discardConfirmation.reviewAgain}
          mobile={isMobile}
          onCancel={onCancelDiscard}
          onDiscard={onConfirmDiscard}
        />
      )}
    </>
  )
}
