import '#components/activity-button.css'
import '#components/async-action-item.css'

import { Activity, LoaderCircle } from 'lucide-react'

import {
  isAsyncActionFailureStatus,
  isAsyncActionRunningStatus,
  useOptionalAsyncActionFeedback,
} from '#async-action-feedback'

type ActivityButtonProps = {
  drawer?: boolean
  activityCount?: number
  isRunning?: boolean
  failed?: boolean
  active?: boolean
  onOpenActivity?: (anchor: HTMLButtonElement) => void
}

export function ActivityButton({
  drawer = false,
  activityCount,
  isRunning: runningOverride,
  failed: failedOverride,
  active,
  onOpenActivity,
}: ActivityButtonProps) {
  const feedback = useOptionalAsyncActionFeedback()
  const actions = feedback?.actions ?? []
  const activityOpen = active ?? feedback?.activityOpen ?? false
  const failedCount = actions.filter((action) =>
    isAsyncActionFailureStatus(action.status),
  ).length
  const runningCount = actions.filter((action) =>
    isAsyncActionRunningStatus(action.status),
  ).length
  const failed = failedOverride ?? failedCount > 0
  const running = !failed && (runningOverride ?? runningCount > 0)
  const empty = (activityCount ?? actions.length) === 0
  // Finished actions need no attention, so only failed and running ones count.
  const count =
    failed || running
      ? (activityCount ?? (failed ? failedCount : runningCount))
      : 0
  const label = empty
    ? 'no actions yet'
    : failed
      ? `${String(count)} failed`
      : running
        ? `${String(count)} running`
        : 'no new results'
  return (
    <button
      aria-expanded={activityOpen}
      aria-haspopup="dialog"
      aria-label={`Activity, ${label}`}
      className={`async-action-activity-button${drawer ? ' is-drawer' : ''}${empty ? ' is-empty' : ''}${activityOpen ? ' is-open' : ''}`}
      type="button"
      onClick={(event) => {
        if (onOpenActivity !== undefined) {
          onOpenActivity(event.currentTarget)
        } else {
          feedback?.openActivity(undefined, event.currentTarget)
        }
      }}
    >
      <Activity aria-hidden="true" size={drawer ? 16 : 14} />
      <span>Activity</span>
      {count > 0 ? (
        <span
          className={`async-action-activity-state ${failed ? 'is-error' : 'is-running'}`}
        >
          {running ? (
            <LoaderCircle
              aria-hidden="true"
              className="async-action-spinner"
              size={11}
              strokeWidth={2.5}
            />
          ) : null}
          {String(count)}
        </span>
      ) : null}
    </button>
  )
}
