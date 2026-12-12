import '#components/restart-all-dialog.css'

import { ConfirmDialog } from '#components/confirm-dialog'
import type {
  RestartAllDialogState,
  RestartAllEngine,
} from '#restart-all-types'

type RestartAllDialogProps = {
  state: RestartAllDialogState
  mobile?: boolean
  onCancel: () => void
  onConfirm: () => void
  onEngineChange: (engine: RestartAllEngine) => void
}

function isRestartAllEngine(value: string): value is RestartAllEngine {
  return value === 'all' || value === 'claude' || value === 'codex'
}

export function RestartAllDialog({
  state,
  mobile = false,
  onCancel,
  onConfirm,
  onEngineChange,
}: RestartAllDialogProps) {
  if (state.kind === 'loading-preview') {
    return (
      <ConfirmDialog
        title="Checking restart targets"
        description="Checking which live sessions can be restarted."
        confirmLabel="Restart sessions"
        pending
        pendingLabel="Checking…"
        hideCancel
        mobile={mobile}
        className="restart-all-dialog"
        onCancel={onCancel}
        onConfirm={onConfirm}
      />
    )
  }
  if (state.kind === 'error') {
    return (
      <ConfirmDialog
        title="Could not complete the bulk action"
        description={state.message}
        confirmLabel="Done"
        hideCancel
        mobile={mobile}
        className="restart-all-dialog"
        onCancel={onCancel}
        onConfirm={onCancel}
      />
    )
  }
  const { mode, preview } = state
  const isImmediate = mode === 'immediate'
  const previewLoading = state.previewLoading === true
  return (
    <ConfirmDialog
      title={
        isImmediate
          ? 'Restart all live sessions now?'
          : 'Restart all live sessions when idle?'
      }
      description={
        isImmediate
          ? 'Immediate restart stops each current turn, background task, and subagent before resuming the same conversation.'
          : 'Each live session restarts after its current turn, background tasks, and subagents finish.'
      }
      confirmLabel={isImmediate ? 'Restart all now' : 'Restart all when idle'}
      confirmDisabled={preview.targets.length === 0 || previewLoading}
      confirmVariant={isImmediate ? 'danger' : 'default'}
      mobile={mobile}
      className="restart-all-dialog"
      onCancel={onCancel}
      onConfirm={onConfirm}
    >
      <label className="restart-all-dialog-engine-filter">
        Engine
        <select
          aria-label="Engine"
          value={state.engine}
          onChange={(event) => {
            if (isRestartAllEngine(event.currentTarget.value)) {
              onEngineChange(event.currentTarget.value)
            }
          }}
        >
          <option value="all">All engines</option>
          <option value="claude">Claude Code</option>
          <option value="codex">Codex</option>
        </select>
      </label>
      <p className="restart-all-dialog-summary">
        {previewLoading
          ? 'Checking session targets…'
          : `${String(preview.targets.length)} to restart · ${String(preview.excluded.length)} excluded · ${String(preview.unknown.length)} unknown`}
      </p>
      {preview.targets.length === 0 && !previewLoading ? (
        <p>No live sessions can be restarted.</p>
      ) : null}
    </ConfirmDialog>
  )
}
