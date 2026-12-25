import '#components/conversation-status-band-running-work.css'

import { Fragment, type ReactNode } from 'react'

import { useBackgroundTaskElapsedSeconds } from '#components/background-task-elapsed-context'
import type { RunningWorkGroup } from '#components/conversation-status-band-state'
import { formatElapsedTime } from '#components/format-elapsed-time'

export function BackgroundTaskElapsedTime({
  elapsedSeconds,
}: {
  elapsedSeconds: number
}) {
  return formatElapsedTime(useBackgroundTaskElapsedSeconds(elapsedSeconds))
}

export function RunningWorkCounts({
  groups,
}: {
  groups: readonly RunningWorkGroup[]
}) {
  return (
    <span className="conversation-status-band-counts">
      {groups.map(({ label }, index) => (
        <Fragment key={label}>
          {index > 0 ? <span aria-hidden="true">·</span> : null}
          <span>{label}</span>
        </Fragment>
      ))}
    </span>
  )
}

export function RunningWorkDetails({
  id,
  lead,
  groups,
  describe = (text) => text,
}: {
  id: string
  // The command of a turn, or the reason of a wait.
  lead: ReactNode
  groups: readonly RunningWorkGroup[]
  describe?: (text: string) => ReactNode
}) {
  return (
    <div
      className="conversation-status-band-running-work"
      id={id}
      aria-label="Full status details"
    >
      {lead == null || lead === '' ? null : (
        <p className="conversation-status-band-running-lead">{lead}</p>
      )}
      {groups.map(({ label, tasks }) => (
        <Fragment key={label}>
          <p className="conversation-status-band-running-heading">{label}</p>
          <ul>
            {tasks.map((task) => (
              <li key={task.id}>
                <span>{describe(task.description)}</span>
                <span aria-hidden="true">·</span>
                <span>
                  <BackgroundTaskElapsedTime
                    elapsedSeconds={task.elapsedSeconds}
                  />
                </span>
              </li>
            ))}
          </ul>
        </Fragment>
      ))}
    </div>
  )
}
