import '#components/async-action-item.css'

import type { AsyncActionStatus } from '#async-action-model'
import { keepFocusOnRemoval } from '#components/keep-focus-on-removal'

type AsyncActionCommandControlsProps = {
  status: AsyncActionStatus
  onCancel?: (() => void) | undefined
  onShowOutput?: (() => void) | undefined
}

/** The buttons of a command in a toast or an Activity row. */
export function AsyncActionCommandControls({
  status,
  onCancel,
  onShowOutput,
}: AsyncActionCommandControlsProps) {
  if (status === 'runningCommand') {
    return (
      <div className="async-action-controls async-action-controls--cancel">
        <button type="button" ref={keepFocusOnRemoval} onClick={onCancel}>
          Cancel
        </button>
      </div>
    )
  }
  return status === 'commandFailed' || status === 'commandTimedOut' ? (
    <div className="async-action-controls async-action-controls--command-output">
      <button type="button" onClick={onShowOutput}>
        Show output
      </button>
    </div>
  ) : null
}
