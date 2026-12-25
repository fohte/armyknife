import '#components/session-tasks-panel.css'
import '#components/session-info.css'

import { useRef, useState } from 'react'
import { flushSync } from 'react-dom'

import { tqTaskHref } from '#tq-task-href'
import type { SessionTask } from '#types'

const INITIAL_COMPLETED_TASKS = 4

export function SessionTasksPanel({
  tasks,
  primaryTaskId,
  completedOpen,
  onOpenCompleted,
  onMakePrimary,
}: {
  tasks: readonly SessionTask[]
  primaryTaskId: string | null
  completedOpen: boolean
  onOpenCompleted: () => void
  onMakePrimary?: (taskId: string) => Promise<boolean>
}) {
  const listRef = useRef<HTMLUListElement>(null)
  const [showAllCompleted, setShowAllCompleted] = useState(false)
  const [pendingTaskId, setPendingTaskId] = useState<string | null>(null)
  const inProgressTasks = tasks.filter((task) => task.isClosed !== true)
  const completedTasks = tasks.filter((task) => task.isClosed === true)
  const visibleCompletedTasks = !completedOpen
    ? []
    : showAllCompleted
      ? completedTasks
      : completedTasks.slice(0, INITIAL_COMPLETED_TASKS)
  const hiddenCompletedCount =
    completedTasks.length - visibleCompletedTasks.length

  const showCompleted = () => {
    const firstNewIndex = inProgressTasks.length + visibleCompletedTasks.length
    const showsAll =
      completedOpen || completedTasks.length <= INITIAL_COMPLETED_TASKS
    flushSync(() => {
      setShowAllCompleted(completedOpen)
      onOpenCompleted()
    })
    // The pressed row is gone once everything shows, so focus moves on.
    if (showsAll) {
      listRef.current?.querySelectorAll('a')[firstNewIndex]?.focus()
    }
  }

  const makePrimary = async (taskId: string) => {
    if (onMakePrimary === undefined) return
    setPendingTaskId(taskId)
    await onMakePrimary(taskId)
    setPendingTaskId(null)
  }

  const primaryControl = (task: SessionTask) => {
    if (onMakePrimary === undefined) return null
    return task.id === primaryTaskId ? (
      <span className="session-info-row-meta">Primary</span>
    ) : (
      <button
        aria-label={`Make tq-${String(task.number)} primary`}
        className="session-tasks-panel-primary-action"
        type="button"
        disabled={pendingTaskId !== null}
        onClick={() => void makePrimary(task.id)}
      >
        Make primary
      </button>
    )
  }

  return (
    <>
      <ul className="session-tasks-panel-list" ref={listRef}>
        {[...inProgressTasks, ...visibleCompletedTasks].map((task) => {
          const title = `tq-${String(task.number)} ${task.title}`
          return (
            <li
              key={task.id}
              className={`session-info-row${task.isClosed === true ? ' is-completed' : ''}`}
            >
              <span className="session-info-mark" aria-hidden="true" />
              <a
                className="session-info-row-title"
                href={tqTaskHref(task.id)}
                target="_blank"
                rel="noreferrer"
                title={title}
              >
                {title}
              </a>
              {primaryControl(task)}
            </li>
          )
        })}
      </ul>
      {hiddenCompletedCount === 0 ? null : (
        <button
          aria-expanded={completedOpen}
          className="session-info-row session-tasks-panel-completed-toggle"
          type="button"
          onClick={showCompleted}
        >
          {completedOpen
            ? `Show ${String(hiddenCompletedCount)} more`
            : `${String(hiddenCompletedCount)} completed ›`}
        </button>
      )}
    </>
  )
}
