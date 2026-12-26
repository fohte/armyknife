import '#components/async-action-item.css'

import { Trash2 } from 'lucide-react'

type AsyncActionDiscardControlsProps = {
  form: 'toast' | 'row' | 'line'
  canRetry: boolean
  onCloseKeepWorktree?: (() => void) | undefined
  onDiscardChanges?: (() => void) | undefined
  onRetry?: (() => void) | undefined
  onDetails?: (() => void) | undefined
  onOpenInTerminal?: (() => void) | undefined
}

export function AsyncActionDiscardControls({
  form,
  canRetry,
  onCloseKeepWorktree,
  onDiscardChanges,
  onRetry,
  onDetails,
  onOpenInTerminal,
}: AsyncActionDiscardControlsProps) {
  return (
    <>
      <span className="async-action-control-caption">Close anyway</span>
      <div className="async-action-controls async-action-controls--close-options">
        <button
          type="button"
          aria-label="Close and keep worktree"
          onClick={onCloseKeepWorktree}
        >
          Keep worktree
        </button>
        <button
          className="async-action-discard"
          type="button"
          aria-haspopup="dialog"
          aria-label="Discard changes and close…"
          onClick={() => onDiscardChanges?.()}
        >
          <Trash2 aria-hidden="true" size={13} />
          Discard changes…
        </button>
      </div>
      <div className="async-action-controls async-action-controls--close-secondary">
        {canRetry ? (
          <button type="button" onClick={onRetry}>
            Retry
          </button>
        ) : null}
        <button
          type="button"
          aria-label={form === 'row' ? undefined : 'Details in Activity'}
          onClick={form === 'row' ? onOpenInTerminal : onDetails}
        >
          {form === 'row' ? 'Open in terminal' : 'Details'}
        </button>
      </div>
    </>
  )
}
