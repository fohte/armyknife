import '#components/restart-all-dialog.css'

import { ConfirmDialog } from '#components/confirm-dialog'
import type {
  RestartAllDialogState,
  RestartAllEngine,
} from '#restart-all-types'
import type { Session } from '#types'

type RestartAllDialogProps = {
  state: RestartAllDialogState
  sessions: readonly Pick<Session, 'id' | 'title'>[]
  mobile?: boolean
  onCancel: () => void
  onConfirm: () => void
  onEngineChange: (engine: RestartAllEngine) => void
}

function sessionTitle(
  sessionId: string,
  sessionsById: ReadonlyMap<string, string>,
) {
  return sessionsById.get(sessionId) ?? sessionId
}

function isRestartAllEngine(value: string): value is RestartAllEngine {
  return value === 'all' || value === 'claude' || value === 'codex'
}

export function RestartAllDialog({
  state,
  sessions,
  mobile = false,
  onCancel,
  onConfirm,
  onEngineChange,
}: RestartAllDialogProps) {
  const sessionsById = new Map(
    sessions.map(({ id, title }) => [id, title] as const),
  )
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
  if (state.kind === 'canceling') {
    return (
      <ConfirmDialog
        title="Canceling scheduled restarts"
        description="Checking every session with a restart scheduled for when idle."
        confirmLabel="Done"
        pending
        pendingLabel="Canceling…"
        hideCancel
        mobile={mobile}
        className="restart-all-dialog"
        onCancel={onCancel}
        onConfirm={onCancel}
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
  if (state.kind === 'cancel-result') {
    return (
      <ConfirmDialog
        title="Scheduled restarts canceled"
        description={`Canceled ${String(state.response.cancelled.length)} scheduled restart${state.response.cancelled.length === 1 ? '' : 's'}.`}
        confirmLabel="Done"
        hideCancel
        mobile={mobile}
        className="restart-all-dialog"
        onCancel={onCancel}
        onConfirm={onCancel}
      >
        {state.response.failed.length === 0 ? null : (
          <SessionReasonList
            heading="Could not cancel"
            sessionsById={sessionsById}
            entries={state.response.failed}
          />
        )}
      </ConfirmDialog>
    )
  }
  if (state.kind === 'restart-result') {
    const { preview, response } = state
    const restarted = response.results.filter(
      ({ outcome }) => outcome === 'restarted',
    ).length
    const scheduled = response.results.filter(
      ({ outcome }) => outcome === 'scheduled',
    ).length
    const postExcluded = response.results
      .filter(({ outcome }) => outcome === 'excluded')
      .map(({ sessionId, reason }) => ({
        sessionId,
        reason: reason ?? 'The session was excluded during processing.',
      }))
    const failed = response.results
      .filter(({ outcome }) => outcome === 'failed')
      .map(({ sessionId, reason }) => ({
        sessionId,
        reason: reason ?? 'The restart failed.',
      }))
    const excluded = [...preview.excluded, ...postExcluded]
    return (
      <ConfirmDialog
        title="Bulk restart results"
        description={
          <span className="restart-all-dialog-summary">
            Restarted {String(restarted)} · Scheduled {String(scheduled)} ·
            Excluded {String(excluded.length)} · Unknown{' '}
            {String(preview.unknown.length)} · Failed {String(failed.length)}
          </span>
        }
        confirmLabel="Done"
        hideCancel
        mobile={mobile}
        className="restart-all-dialog"
        onCancel={onCancel}
        onConfirm={onCancel}
      >
        {excluded.length === 0 ? null : (
          <SessionReasonList
            heading="Excluded"
            sessionsById={sessionsById}
            entries={excluded}
          />
        )}
        {preview.unknown.length === 0 ? null : (
          <SessionReasonList
            heading="Could not verify session status"
            sessionsById={sessionsById}
            entries={preview.unknown}
          />
        )}
        {failed.length === 0 ? null : (
          <SessionReasonList
            heading="Failed"
            sessionsById={sessionsById}
            entries={failed}
          />
        )}
      </ConfirmDialog>
    )
  }

  const { mode, preview } = state
  const isImmediate = mode === 'immediate'
  const previewLoading =
    state.kind === 'confirm' && state.previewLoading === true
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
      pending={state.kind === 'submitting'}
      pendingLabel="Restarting…"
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
          disabled={previewLoading || state.kind === 'submitting'}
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

function SessionReasonList({
  heading,
  sessionsById,
  entries,
}: {
  heading: string
  sessionsById: ReadonlyMap<string, string>
  entries: readonly { sessionId: string; reason: string }[]
}) {
  return (
    <section className="restart-all-dialog-list">
      <h3>{heading}</h3>
      <ul>
        {entries.map(({ sessionId, reason }) => (
          <li key={sessionId}>
            <strong>{sessionTitle(sessionId, sessionsById)}</strong>
            <span>{reason}</span>
          </li>
        ))}
      </ul>
    </section>
  )
}
