import '#components/running-tasks-panel.css'
import '#components/session-info.css'

import { useId } from 'react'

import { useBackgroundTaskElapsedSeconds } from '#components/background-task-elapsed-context'
import { formatElapsedTime } from '#components/format-elapsed-time'
import { BackgroundTaskOutput } from '#components/running-task-output'
import type { BackgroundTask } from '#types'

type BackgroundTaskRowViewProps = {
  task: BackgroundTask
  isOpen: boolean
  output: string | null
  error: string | null
  onToggle: () => void
}

export function BackgroundTaskRowView({
  task,
  isOpen,
  output,
  error,
  onToggle,
}: BackgroundTaskRowViewProps) {
  const outputId = useId()

  return (
    <li>
      <button
        aria-controls={outputId}
        aria-expanded={isOpen}
        className="session-info-row"
        onClick={onToggle}
        type="button"
      >
        <span className="session-info-mark" aria-hidden="true" />
        <span className="session-info-row-title" title={task.description}>
          {task.description}
        </span>
        <span className="session-info-row-meta">
          <BackgroundTaskElapsedTime elapsedSeconds={task.elapsedSeconds} />
        </span>
      </button>
      {isOpen ? (
        <BackgroundTaskOutput id={outputId} output={output} error={error} />
      ) : null}
    </li>
  )
}

function BackgroundTaskElapsedTime({
  elapsedSeconds,
}: {
  elapsedSeconds: number
}) {
  return formatElapsedTime(useBackgroundTaskElapsedSeconds(elapsedSeconds))
}
