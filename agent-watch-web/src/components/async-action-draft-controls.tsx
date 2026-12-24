import '#components/async-action-item.css'

import type { AsyncActionStatus } from '#async-action-model'

type AsyncActionDraftControlsProps = {
  status: AsyncActionStatus
  form: 'toast' | 'row' | 'line'
  onCompare?: (() => void) | undefined
  onOpenDraft?: (() => void) | undefined
}

/** The buttons of a notification about a draft. */
export function AsyncActionDraftControls({
  status,
  form,
  onCompare,
  onOpenDraft,
}: AsyncActionDraftControlsProps) {
  if (status === 'editorUnresponsive') {
    return (
      <div className="async-action-controls async-action-controls--open-draft">
        <button type="button" onClick={onOpenDraft}>
          Open draft
        </button>
      </div>
    )
  }
  return (status === 'prConflict' || status === 'draftConflict') &&
    form === 'toast' ? (
    <div className="async-action-controls">
      <button type="button" onClick={onCompare}>
        Compare
      </button>
    </div>
  ) : null
}
