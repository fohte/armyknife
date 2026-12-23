import '#components/restart-all-dialog.css'

import { ConfirmDialog } from '#components/confirm-dialog'
import { restartAllSelection } from '#restart-all-selection'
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
  onUpdateToLatestModelChange: (updateToLatestModel: boolean) => void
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
  onUpdateToLatestModelChange,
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
  const isCodex = state.engine === 'codex'
  const { update, onlyStopped, blocked } = restartAllSelection(state)
  const restart = isImmediate ? 'Restart now' : 'Restart when idle'
  const runningRow = (
    name: string,
    engine: 'claude' | 'codex',
    latest: boolean,
  ) => {
    const count = preview.targets.filter(
      (target) => target.engine === engine,
    ).length
    return {
      name,
      count,
      effect:
        count === 0
          ? 'Nothing to restart'
          : `${restart} on the ${latest ? 'latest' : 'same'} model`,
      changes: latest && count > 0,
    }
  }
  const claudeRow = runningRow('Running Claude Code', 'claude', update)
  const codexRow = runningRow('Running Codex', 'codex', false)
  const stoppedRow = {
    name: 'Stopped Claude Code',
    count: preview.stopped.length,
    effect: update
      ? 'Stay stopped. Latest model the next time they resume'
      : 'No change',
    changes: update,
  }
  const rows = isCodex
    ? [codexRow]
    : state.engine === 'claude'
      ? [claudeRow, stoppedRow]
      : [claudeRow, codexRow, stoppedRow]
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
      confirmLabel={
        onlyStopped
          ? `Update ${String(preview.stopped.length)} stopped`
          : isImmediate
            ? 'Restart all now'
            : 'Restart all when idle'
      }
      confirmDisabled={blocked || previewLoading}
      confirmVariant={isImmediate && !onlyStopped ? 'danger' : 'default'}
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
      <div className="restart-all-dialog-latest">
        <label>
          <input
            type="checkbox"
            checked={update}
            disabled={isCodex}
            onChange={(event) => {
              onUpdateToLatestModelChange(event.currentTarget.checked)
            }}
          />
          Update to the latest model
        </label>
        <p>
          {isCodex
            ? 'Not available for Codex. Codex sessions keep their model.'
            : 'Opus stays Opus, and Sonnet stays Sonnet.'}
        </p>
      </div>
      {previewLoading ? (
        <p className="restart-all-dialog-summary">Checking session targets…</p>
      ) : (
        <>
          <table className="restart-all-dialog-sessions">
            <caption className="sr-only">What happens to each session</caption>
            <tbody>
              {rows.map((row) => (
                <tr key={row.name}>
                  <th scope="row">{row.name}</th>
                  <td>{row.count}</td>
                  <td className={row.changes ? 'is-changing' : undefined}>
                    {row.effect}
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
          <p className="restart-all-dialog-summary">
            {`${String(preview.excluded.length)} excluded · ${String(preview.unknown.length)} unknown`}
          </p>
          {blocked ? <p>No live sessions can be restarted.</p> : null}
        </>
      )}
    </ConfirmDialog>
  )
}
