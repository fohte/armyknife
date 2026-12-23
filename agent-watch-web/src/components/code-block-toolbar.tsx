import { Check, Clock, LoaderCircle, Play, X } from 'lucide-react'
import type { Ref } from 'react'

import { CodeBlockCopyButton } from '#components/code-block-copy-button'
import type { CopyStatus } from '#components/use-copy-to-clipboard'

export type CodeBlockRunState =
  | { status: 'idle' }
  // `cwd` is null until the server has answered.
  | { status: 'counting'; seconds: number; cwd: string | null }
  | { status: 'running'; elapsedSeconds: number }
  // `onShowOutput` is absent when the message of the result is not known.
  | { status: 'succeeded' | 'timedOut'; onShowOutput?: () => void }
  | { status: 'failed'; exitCode: number; onShowOutput?: () => void }

export type CodeBlockRun = {
  state: CodeBlockRunState
  onRun: () => void
  onCancel: () => void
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
  { status: 'idle' | 'counting' | 'running' }
>

export function formatRunningTime(seconds: number) {
  return `${String(Math.floor(seconds / 60))}:${String(seconds % 60).padStart(2, '0')}`
}

export function describeEndedRun(state: EndedState) {
  return state.status === 'failed'
    ? { Icon: X, label: `Exit ${String(state.exitCode)}` }
    : state.status === 'timedOut'
      ? { Icon: Clock, label: 'Timed out' }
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
          <span className="code-block-running" role="status">
            <LoaderCircle size={13} aria-hidden="true" />
            Running {formatRunningTime(run.state.elapsedSeconds)}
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
