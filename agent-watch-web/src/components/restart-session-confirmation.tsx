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
      description={`Restarting “${sessionTitle}” stops the current turn, background tasks, and subagents. The same conversation will resume in the same pane.`}
      confirmLabel="Restart session"
      confirmVariant="default"
      mobile={mobile}
      trapFocus={mobile}
      className="restart-session-confirmation"
      onCancel={onCancel}
      onConfirm={onConfirm}
    />
  )
}
