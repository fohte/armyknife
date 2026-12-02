import { SessionCloseConfirmation } from '#components/session-close-confirmation'
import { SessionDiscardConfirmation } from '#components/session-discard-confirmation'
import type { Session } from '#types'
import type { SessionDiscardConfirmationState } from '#use-session-close'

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
        <SessionCloseConfirmation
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
          branchName={discardConfirmation.branchName}
          worktreePath={discardConfirmation.worktreePath}
          changes={discardConfirmation.changes}
          commits={discardConfirmation.commits}
          reviewAgain={discardConfirmation.reviewAgain}
          mobile={isMobile}
          onCancel={onCancelDiscard}
          onDiscard={onConfirmDiscard}
        />
      )}
    </>
  )
}
