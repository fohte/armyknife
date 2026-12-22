import '#components/restart-session-confirmation.css'
import '#components/session-row.css'

import { ConfirmDialog } from '#components/confirm-dialog'
import {
  sessionRowStatusClassName,
  type SessionRowStatusData,
  sessionRowStatusLabel,
} from '#session-row-status'

type RestartSessionConfirmationProps = {
  session: SessionRowStatusData & { title: string }
  mobile?: boolean
  onCancel: () => void
  onConfirm: () => void
}

export function RestartSessionConfirmation({
  session,
  mobile = false,
  onCancel,
  onConfirm,
}: RestartSessionConfirmationProps) {
  const statusLabel = sessionRowStatusLabel(session)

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
        <span
          className={`${sessionRowStatusClassName(session)} session-row-status--confirmation`}
        >
          <span aria-hidden="true" className="session-row-status-mark" />
          <span>{statusLabel}</span>
        </span>
        <strong title={session.title}>{session.title}</strong>
      </div>
    </ConfirmDialog>
  )
}
