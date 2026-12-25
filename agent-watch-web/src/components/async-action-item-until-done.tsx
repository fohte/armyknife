import '#components/async-action-item.css'

import type { AsyncAction } from '#async-action-feedback'
import { copyAsyncAction } from '#components/async-action-item-copy'

type UntilDoneAction = AsyncAction & { kind: 'until_done' }

type AsyncActionItemUntilDoneProps = {
  action: UntilDoneAction
  form: 'toast' | 'row'
  onOpenSession?: (() => void) | undefined
  onDetails?: (() => void) | undefined
}

export function AsyncActionItemUntilDone({
  action,
  form,
  onOpenSession,
  onDetails,
}: AsyncActionItemUntilDoneProps) {
  const { title } = copyAsyncAction(action)
  const sessionLabel = action.sessionLabel ?? action.sessionTitle
  const isFailed = action.status === 'untilDoneFailed'
  const hasOutcome =
    action.status === 'untilDoneResumed' || action.status === 'untilDoneFailed'

  return (
    <>
      <div className="async-action-heading">
        <strong>{title}</strong>
      </div>
      {form === 'row' && onOpenSession !== undefined ? (
        <button
          aria-label={`Open session: ${sessionLabel}`}
          className="async-action-session-link async-action-session--until-done"
          type="button"
          onClick={onOpenSession}
        >
          {sessionLabel}
        </button>
      ) : (
        <span className="async-action-session async-action-session--until-done">
          {sessionLabel}
        </span>
      )}
      {action.message !== undefined ? <span>{action.message}</span> : null}
      {action.error !== undefined ? (
        <span className="async-action-error async-action-error--until-done">
          {action.error}
        </span>
      ) : null}
      {hasOutcome && onOpenSession !== undefined ? (
        <div
          className={`async-action-controls async-action-controls--until-done-${isFailed ? 'failed' : 'resumed'}`}
        >
          <button
            type="button"
            aria-label="Open the session"
            onClick={onOpenSession}
          >
            Open
          </button>
          {isFailed && onDetails !== undefined ? (
            <button
              type="button"
              aria-label="Details in Activity"
              onClick={onDetails}
            >
              Details
            </button>
          ) : null}
        </div>
      ) : null}
    </>
  )
}
