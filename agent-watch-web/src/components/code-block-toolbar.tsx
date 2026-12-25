import { Ban, Check, LoaderCircle, Play, X } from 'lucide-react'
import { type Ref, useContext } from 'react'

import { CodeBlockCopyButton } from '#components/code-block-copy-button'
import { keepFocusOnRemoval } from '#components/keep-focus-on-removal'
import { SettledCardContext } from '#components/settled-card-context'
import type { CopyStatus } from '#components/use-copy-to-clipboard'

export type CodeBlockRunState =
  | { status: 'idle' }
  // `cwd` is null until the server has answered.
  | { status: 'counting'; seconds: number; cwd: string | null }
  | { status: 'running'; elapsedSeconds: number; output?: string }
  | { status: 'cancelling'; output?: string }
  // `onShowOutput` is absent when the message of the result is not known.
  | {
      status: 'succeeded' | 'cancelled'
      onShowOutput?: () => void
    }
  | { status: 'failed'; exitCode: number; onShowOutput?: () => void }

export type CodeBlockRun = {
  state: CodeBlockRunState
  onRun: () => void
  // Ends the count, before anything runs.
  onCancel: () => void
  // Stops the running command.
  onStop: () => void
  runButtonRef?: Ref<HTMLButtonElement>
  cancelButtonRef?: Ref<HTMLButtonElement>
}

type CodeBlockToolbarProps = {
  language: string
  copyStatus: CopyStatus
  onCopy: () => void
  run?: CodeBlockRun | undefined
}

type EndedState = Exclude<
  CodeBlockRunState,
  { status: 'idle' | 'counting' | 'running' | 'cancelling' }
>

// Empty when there is nothing to show under the command.
export function runOutput(state: CodeBlockRunState | undefined) {
  return state?.status === 'running' || state?.status === 'cancelling'
    ? (state.output ?? '')
    : ''
}

export function formatRunningTime(seconds: number) {
  const pad = (value: number) => String(value).padStart(2, '0')
  const hours = Math.floor(seconds / 3600)
  const minutes = Math.floor(seconds / 60) % 60
  const rest = pad(seconds % 60)
  return hours > 0
    ? `${String(hours)}:${pad(minutes)}:${rest}`
    : `${String(minutes)}:${rest}`
}

export function describeEndedRun(state: EndedState) {
  return state.status === 'failed'
    ? { Icon: X, label: `Exit ${String(state.exitCode)}` }
    : state.status === 'cancelled'
      ? { Icon: Ban, label: 'Cancelled' }
      : { Icon: Check, label: 'Ran' }
}

function RunResult({ state }: { state: EndedState }) {
  const { Icon, label } = describeEndedRun(state)
  const content = (
    <>
      <Icon size={13} aria-hidden="true" />
      <span>{label}</span>
    </>
  )
  return state.onShowOutput === undefined ? (
    <span className="code-block-result" data-status={state.status}>
      {content}
    </span>
  ) : (
    <button
      type="button"
      className="code-block-result"
      data-status={state.status}
      aria-label={`${label}, show output`}
      onClick={state.onShowOutput}
    >
      {content}
    </button>
  )
}

export function CodeBlockToolbar({
  language,
  copyStatus,
  onCopy,
  run,
}: CodeBlockToolbarProps) {
  const state = run?.state
  const isSettled = useContext(SettledCardContext) !== null
  return (
    <div className="syntax-code-block-toolbar">
      {state?.status === 'counting' ? (
        <span className="code-block-directory">
          {state.cwd === null ? null : (
            <>
              in <span className="code-block-cwd">{state.cwd}</span>
            </>
          )}
        </span>
      ) : (
        <span className="syntax-code-block-language">{language}</span>
      )}
      <div className="syntax-code-block-actions">
        {run === undefined ? null : run.state.status === 'counting' ? (
          <>
            <span className="code-block-count" role="status">
              Runs in {run.state.seconds} s
            </span>
            <button
              type="button"
              className="code-block-cancel-button"
              ref={run.cancelButtonRef}
              onClick={run.onCancel}
            >
              <X size={13} aria-hidden="true" />
              Cancel
            </button>
          </>
        ) : run.state.status === 'running' ? (
          <>
            <span className="code-block-running" role="status">
              <LoaderCircle size={13} aria-hidden="true" />
              Running {formatRunningTime(run.state.elapsedSeconds)}
            </span>
            <button
              // Keeps the focus of the Cancel of the count off this button.
              key="stop"
              type="button"
              className="code-block-stop-button"
              ref={keepFocusOnRemoval}
              onClick={run.onStop}
            >
              <X size={13} aria-hidden="true" />
              Cancel
            </button>
          </>
        ) : run.state.status === 'cancelling' ? (
          <span
            className="code-block-running"
            data-status="cancelling"
            role="status"
          >
            <LoaderCircle size={13} aria-hidden="true" />
            Cancelling…
          </span>
        ) : (
          <>
            {run.state.status === 'idle' ? null : (
              <RunResult state={run.state} />
            )}
            <button
              type="button"
              className="code-block-run-button"
              ref={run.runButtonRef}
              disabled={isSettled}
              onClick={run.onRun}
            >
              <Play size={13} aria-hidden="true" />
              <strong>Run</strong>
            </button>
          </>
        )}
        {state?.status === 'counting' ? null : (
          <CodeBlockCopyButton onCopy={onCopy} status={copyStatus} />
        )}
      </div>
    </div>
  )
}
