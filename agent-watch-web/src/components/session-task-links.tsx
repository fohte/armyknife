import '#components/session-task-links.css'

import { tqTaskHref } from '#tq-task-href'
import type { SessionTask } from '#types'

function SessionTaskId({
  priority,
  number,
  includePriority,
}: Pick<SessionTask, 'priority' | 'number'> & { includePriority: boolean }) {
  return (
    <span className="session-task-link-id">
      {priority === null || !includePriority ? null : (
        <span className="session-task-priority">P{String(priority)}</span>
      )}
      {priority === null || !includePriority ? '' : ' '}tq-{String(number)}
    </span>
  )
}

export function SessionTaskLinks({
  task,
  tasks,
  onOpenTasks,
  showPriority = true,
}: {
  task: SessionTask | null
  tasks: readonly SessionTask[]
  onOpenTasks: () => void
  showPriority?: boolean
}) {
  if (task === null) return null

  const selectableTasks = tasks.filter(
    (linkedTask) => linkedTask.id === task.id || linkedTask.isClosed !== true,
  )

  const additionalTaskCount = selectableTasks.length - 1

  return (
    <div className="session-task-line">
      <a
        className="conversation-task-link"
        href={tqTaskHref(task.id)}
        target="_blank"
        rel="noreferrer"
        title={`tq-${String(task.number)} ${task.title}`}
      >
        <SessionTaskId
          priority={task.priority}
          number={task.number}
          includePriority={showPriority}
        />{' '}
        <span className="session-task-title-slot">
          <span className="session-task-title">{task.title}</span>
        </span>
      </a>
      {additionalTaskCount > 0 ? (
        <button
          className="session-task-links"
          type="button"
          aria-label={`Show ${String(additionalTaskCount)} linked tq ${additionalTaskCount === 1 ? 'task' : 'tasks'} in the session info`}
          title="Show linked tq tasks"
          onClick={() => {
            onOpenTasks()
          }}
        >
          +{String(additionalTaskCount)}
        </button>
      ) : null}
    </div>
  )
}
