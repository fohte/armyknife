import { SessionCloseConfirmation } from '#components/session-close-confirmation'
import { SessionDiscardConfirmation } from '#components/session-discard-confirmation'
import type { Session } from '#types'
import type { SessionDiscardConfirmationState } from '#use-session-close'

export function AppWorkspaceSessionConfirmations({
  isMobile,
  closeConfirmationSession,
  discardConfirmation,
  onCancelClose,
  onConfirmClose,
  onCancelDiscard,
  onConfirmDiscard,
}: {
  isMobile: boolean
  closeConfirmationSession: Session | undefined
  discardConfirmation: SessionDiscardConfirmationState | undefined
  onCancelClose: () => void
  onConfirmClose: (sessionId: string) => void
  onCancelDiscard: () => void
  onConfirmDiscard: () => void
}) {
  return (
    <>
      {closeConfirmationSession === undefined ? null : (
        <SessionCloseConfirmation
          session={closeConfirmationSession}
          mobile={isMobile}
          onCancel={onCancelClose}
          onConfirm={() => {
            onConfirmClose(closeConfirmationSession.id)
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
