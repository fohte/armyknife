import '#components/running-tasks-panel.css'
import '#components/session-info.css'

import type { ReactNode } from 'react'

import { useBackgroundTaskElapsedSeconds } from '#components/background-task-elapsed-context'
import { formatElapsedTime } from '#components/format-elapsed-time'
import type { BackgroundTask } from '#types'

type RunningTasksPanelViewProps = {
  subagents: readonly BackgroundTask[]
  backgroundTaskRows: readonly ReactNode[]
}

export function RunningTasksPanelView({
  subagents,
  backgroundTaskRows,
}: RunningTasksPanelViewProps) {
  return (
    <ul className="running-tasks-panel">
      {subagents.map((task) => (
        <li className="session-info-row" key={task.id}>
          <span className="session-info-mark" aria-hidden="true" />
          <span
            className="session-info-row-title"
            title={`${task.agentType ?? 'Agent'}: ${task.description}`}
          >
            {task.description}
          </span>
          <SubagentElapsedTime elapsedSeconds={task.elapsedSeconds} />
        </li>
      ))}
      {backgroundTaskRows}
    </ul>
  )
}

function SubagentElapsedTime({ elapsedSeconds }: { elapsedSeconds: number }) {
  return (
    <span className="session-info-row-meta">
      {formatElapsedTime(useBackgroundTaskElapsedSeconds(elapsedSeconds))}
    </span>
  )
}
