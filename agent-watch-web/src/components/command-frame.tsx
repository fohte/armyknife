import '#components/syntax-code-block.css'
import '#components/command-frame.css'

import { LoaderCircle, Play, TextAlignStart, X } from 'lucide-react'
import { type ComponentProps, useContext } from 'react'

import { CodeBlockCopyButton } from '#components/code-block-copy-button'
import {
  type CodeBlockRun,
  describeEndedRun,
  formatRunningTime,
  runOutput,
} from '#components/code-block-toolbar'
import { CommandOutput } from '#components/command-output'
import { keepFocusOnRemoval } from '#components/keep-focus-on-removal'
import { SettledCardContext } from '#components/settled-card-context'
import type { CopyStatus } from '#components/use-copy-to-clipboard'

type CommandFrameProps = Omit<ComponentProps<'div'>, 'children'> & {
  // Null while unknown, including when the server cannot tell it.
  cwd: string | null
  run: CodeBlockRun
  copyStatus: CopyStatus
  onCopy: () => void
}

/** What opens over a command in a sentence, or in a sheet on a phone. */
export function CommandFrame({
  cwd,
  run,
  copyStatus,
  onCopy,
  ...props
}: CommandFrameProps) {
  const { state } = run
  const ended =
    state.status === 'succeeded' ||
    state.status === 'failed' ||
    state.status === 'cancelled'
      ? state
      : null
  const result = ended === null ? null : describeEndedRun(ended)
  const live = state.status === 'running' || state.status === 'cancelling'
  const output = runOutput(state)
  const isSettled = useContext(SettledCardContext) !== null
  return (
    <div
      {...props}
      className="command-frame"
      role="group"
      aria-label="Command"
      data-ended={ended === null ? undefined : true}
      data-live={live ? true : undefined}
    >
      <div className="command-frame-row">
        {ended === null ? (
          <span className="command-frame-directory">
            {cwd === null ? null : (
              <>
                in <span className="code-block-cwd">{cwd}</span>
              </>
            )}
          </span>
        ) : null}
        {state.status === 'running' ? (
          <span
            className="command-frame-status"
            data-status="running"
            role="status"
          >
            <LoaderCircle size={13} aria-hidden="true" />
            Running {formatRunningTime(state.elapsedSeconds)}
          </span>
        ) : null}
        {state.status === 'running' ? (
          <button
            type="button"
            className="command-frame-stop"
            ref={keepFocusOnRemoval}
            onClick={run.onStop}
          >
            <X size={13} aria-hidden="true" />
            Cancel
          </button>
        ) : null}
        {state.status === 'cancelling' ? (
          <span
            className="command-frame-status"
            data-status="cancelling"
            role="status"
          >
            <LoaderCircle size={13} aria-hidden="true" />
            Cancelling…
          </span>
        ) : null}
        {ended === null || result === null ? null : (
          <>
            <span
              className="command-frame-status"
              data-status={ended.status}
              role="status"
            >
              <result.Icon size={13} aria-hidden="true" />
              {result.label}
            </span>
            {ended.onShowOutput === undefined ? null : (
              <button type="button" onClick={ended.onShowOutput}>
                <TextAlignStart size={13} aria-hidden="true" />
                Show output
              </button>
            )}
          </>
        )}
        {state.status === 'idle' || ended !== null ? (
          <button
            type="button"
            className="command-frame-run"
            ref={run.runButtonRef}
            disabled={isSettled}
            onClick={run.onRun}
          >
            <Play size={13} aria-hidden="true" />
            <strong>{ended === null ? 'Run' : 'Run again'}</strong>
          </button>
        ) : null}
        {state.status === 'counting' ? (
          <>
            <span className="command-frame-count" role="status">
              Runs in {state.seconds} s
            </span>
            <button
              type="button"
              className="command-frame-cancel"
              ref={run.cancelButtonRef}
              onClick={run.onCancel}
            >
              <X size={13} aria-hidden="true" />
              Cancel
            </button>
          </>
        ) : (
          <CodeBlockCopyButton onCopy={onCopy} status={copyStatus} />
        )}
      </div>
      {output === '' ? null : <CommandOutput output={output} />}
    </div>
  )
}
