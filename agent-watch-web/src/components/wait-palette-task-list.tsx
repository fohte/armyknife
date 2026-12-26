import '#components/wait-palette.css'
import '#components/wait-palette-task.css'

import { formatLastUsed } from '#components/format-last-used'
import type { WaitPaletteTaskList as TaskList } from '#components/wait-palette-types'
import type { OpenTqTask } from '#session-task-api'

export const WAIT_PALETTE_TASK_LIST_ID = 'wait-palette-tq-tasks'

export function waitPaletteTaskDomId(taskId: string) {
  return `wait-palette-tq-task-${taskId}`
}

type WaitPaletteTaskListProps = {
  list: TaskList
  now: Date
  // Null on a phone, where no row is highlighted for Enter.
  activeTaskId: string | null
  isMobile: boolean
  onLink: (task: OpenTqTask) => void
  onCreate: () => void
  onRetry: () => void
}

function taskDetail(task: OpenTqTask, now: Date) {
  return [
    'tq task',
    task.priority === undefined ? null : `P${String(task.priority)}`,
    task.project ?? null,
    task.updatedAt === null ? null : formatLastUsed(task.updatedAt, now),
  ]
    .filter((part) => part !== null)
    .join(' · ')
}

function Message({
  text,
  isError = false,
  action,
}: {
  text: string
  isError?: boolean
  action?: { label: string; onClick: () => void }
}) {
  return (
    <div
      className="wait-palette-task-message"
      data-error={isError || undefined}
      role={isError ? 'alert' : 'status'}
    >
      <p>{text}</p>
      {action === undefined ? null : (
        <button
          className="wait-palette-task-secondary"
          type="button"
          onClick={action.onClick}
        >
          {action.label}
        </button>
      )}
    </div>
  )
}

const HEADING = 'OPEN TQ TASKS'

export function WaitPaletteTaskList({
  list,
  now,
  activeTaskId,
  isMobile,
  onLink,
  onCreate,
  onRetry,
}: WaitPaletteTaskListProps) {
  if (list.status === 'loading') {
    return (
      <div
        aria-label="Loading tq tasks"
        className="wait-palette-group"
        role="status"
      >
        <h3>{HEADING}</h3>
        {[1, 2, 3, 4].map((row) => (
          <div className="wait-palette-task-skeleton" key={row}>
            <span />
            <span>
              <span />
              <span />
            </span>
          </div>
        ))}
      </div>
    )
  }
  if (list.status === 'failed') {
    return (
      <Message
        isError
        text="Could not load tq tasks."
        action={{ label: 'Retry', onClick: onRetry }}
      />
    )
  }
  if (list.tasks.length === 0) {
    return list.query.trim() === '' ? (
      <Message
        text="No open tq tasks."
        action={{ label: 'Create a tq task for it', onClick: onCreate }}
      />
    ) : (
      <Message text="No tq tasks found." />
    )
  }
  return (
    <section className="wait-palette-group">
      <h3>{HEADING}</h3>
      <div aria-label={HEADING} id={WAIT_PALETTE_TASK_LIST_ID} role="listbox">
        {list.tasks.map((task) => {
          const active = task.id === activeTaskId
          return (
            <button
              aria-selected={active}
              className="wait-palette-row"
              data-active={active || undefined}
              id={waitPaletteTaskDomId(task.id)}
              key={task.id}
              role="option"
              tabIndex={-1}
              type="button"
              onClick={() => {
                onLink(task)
              }}
            >
              <span aria-hidden="true" className="wait-palette-row-icon">
                <span className="wait-palette-task-mark">#</span>
              </span>
              <span className="wait-palette-row-copy">
                <span className="wait-palette-row-title">
                  <code>tq-{task.number}</code>
                  <strong>{task.title}</strong>
                </span>
                <span className="wait-palette-row-detail">
                  {taskDetail(task, now)}
                </span>
              </span>
              <span>{active && !isMobile ? <kbd>↵</kbd> : null}</span>
            </button>
          )
        })}
      </div>
    </section>
  )
}
