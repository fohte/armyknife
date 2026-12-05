import '#components/restart-session-confirmation.css'

import { ConfirmDialog } from '#components/confirm-dialog'

type RestartSessionConfirmationProps = {
  sessionTitle: string
  mobile?: boolean
  onCancel: () => void
  onConfirm: () => void
}

export function RestartSessionConfirmation({
  sessionTitle,
  mobile = false,
  onCancel,
  onConfirm,
}: RestartSessionConfirmationProps) {
  return (
    <ConfirmDialog
      title="Restart this session?"
      description="Restarting now stops the current turn, background tasks, and subagents, then resumes the same conversation in the same pane. Restart when idle waits for them to finish instead."
      confirmLabel="Restart session"
      confirmVariant="default"
      mobile={mobile}
      trapFocus={mobile}
      className="restart-session-confirmation"
      onCancel={onCancel}
      onConfirm={onConfirm}
    >
      <div className="restart-session-confirmation-session">
        <span>Session</span>
        <strong title={sessionTitle}>{sessionTitle}</strong>
      </div>
    </ConfirmDialog>
  )
}
