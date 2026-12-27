import '#components/session-close-confirmation.css'

import { useState } from 'react'

import { BackgroundTaskElapsedStartedAtProvider } from '#components/background-task-elapsed-context'
import { ConfirmDialog } from '#components/confirm-dialog'
import { BackgroundTaskElapsedTime } from '#components/conversation-status-band-running-work'
import { groupRunningWork } from '#components/conversation-status-band-state'
import { SessionStateLabel } from '#components/session-state-label'
import {
  countRunningTasks,
  doneTodosSetAsideForLater,
  getSessionCloseCopy,
  hasDoneTodosSetAsideForLater,
  isStoppedOnBackgroundTasks,
  isWaitingForTodos,
  waitingTodos,
} from '#session-close-copy'
import type { BackgroundTask, Session } from '#types'
import type { SessionRunningWork } from '#use-session-close-running-work'

type SessionCloseConfirmationProps = {
  session: Session
  children?: readonly Session[]
  mobile?: boolean
  // What closing stops. Absent when the session has nothing to list.
  runningWork?: SessionRunningWork | undefined
  onRetry?: () => void
  onCancel: () => void
  onConfirm: (closeChildren: boolean) => void
}

// Stand-ins that give the headings and rows their number before the names are read.
function countedTasks(session: Session): BackgroundTask[] {
  const { backgroundTasks = 0, subagents = 0 } = session.runningTaskCounts ?? {}
  return (
    [
      ['background_task', backgroundTasks],
      ['subagent', subagents],
    ] as const
  ).flatMap(([kind, count]) =>
    Array.from({ length: count }, (_, index) => ({
      id: `${kind}-${String(index)}`,
      description: '',
      elapsedSeconds: 0,
      kind,
    })),
  )
}

function RunningWork({
  session,
  work,
  onRetry,
}: {
  session: Session
  work: SessionRunningWork
  onRetry: (() => void) | undefined
}) {
  if (work.status === 'failed') {
    return (
      <div className="session-close-confirmation-running">
        <div
          className="session-close-confirmation-running-failure"
          role="alert"
        >
          <span>Could not load what is still running.</span>
          <button
            onClick={(event) => {
              // Retrying removes this button, and the dialog hears no keys once focus is on the body.
              event.currentTarget
                .closest('[role="alertdialog"]')
                ?.querySelector<HTMLButtonElement>(
                  '.confirm-dialog-actions button',
                )
                ?.focus()
              onRetry?.()
            }}
            type="button"
          >
            Retry
          </button>
        </div>
      </div>
    )
  }

  const isLoading = work.status === 'loading'
  const tasks = work.status === 'loaded' ? work.tasks : []
  // A session stopped on its tasks keeps the counted headings if none is read.
  const groups = groupRunningWork(
    tasks.length === 0 && (isLoading || isStoppedOnBackgroundTasks(session))
      ? countedTasks(session)
      : tasks,
  )
  if (groups.length === 0) return null

  return (
    <BackgroundTaskElapsedStartedAtProvider
      value={work.status === 'loaded' ? work.loadedAt : null}
    >
      <div
        aria-busy={isLoading || undefined}
        aria-label="Still running"
        className="session-close-confirmation-running"
        role="group"
        // A long list scrolls, also by keyboard.
        tabIndex={0}
      >
        {groups.map((group) => (
          <div key={group.label}>
            <div className="session-close-confirmation-running-heading">
              {group.label}
            </div>
            {isLoading ? (
              <ul aria-hidden="true">
                {group.tasks.map((task) => (
                  <li
                    className="session-close-confirmation-running-bone"
                    key={task.id}
                  >
                    <span />
                    <span />
                  </li>
                ))}
              </ul>
            ) : tasks.length === 0 ? null : (
              <ul>
                {group.tasks.map((task) => (
                  <li key={task.id}>
                    <span>{task.description}</span>
                    <span>
                      <BackgroundTaskElapsedTime
                        elapsedSeconds={task.elapsedSeconds}
                      />
                    </span>
                  </li>
                ))}
              </ul>
            )}
          </div>
        ))}
      </div>
    </BackgroundTaskElapsedStartedAtProvider>
  )
}

export function SessionCloseConfirmation({
  session,
  children = [],
  mobile = false,
  runningWork,
  onRetry,
  onCancel,
  onConfirm,
}: SessionCloseConfirmationProps) {
  const isStopped = isStoppedOnBackgroundTasks(session)
  const tasks = runningWork?.status === 'loaded' ? runningWork.tasks : undefined
  // The counts speak until the list is read, and for a stopped session whose list is empty.
  const runningCount =
    tasks === undefined || (isStopped && tasks.length === 0)
      ? countRunningTasks(session)
      : tasks.length
  const copy = getSessionCloseCopy(session, runningCount)
  const showsDoneTodos = hasDoneTodosSetAsideForLater(session)
  const todos = showsDoneTodos
    ? doneTodosSetAsideForLater(session)
    : waitingTodos(session)
  const showsWaitingTodos = isWaitingForTodos(session)
  const [closeChildren, setCloseChildren] = useState<boolean | null>(null)

  return (
    <ConfirmDialog
      className="session-close-confirmation"
      title={copy.title}
      description={copy.description}
      confirmLabel={copy.confirmLabel}
      confirmDisabled={children.length > 0 && closeChildren === null}
      confirmVariant="danger"
      mobile={mobile}
      trapFocus={mobile}
      onCancel={onCancel}
      onConfirm={() => {
        onConfirm(closeChildren === true)
      }}
    >
      <div className="session-close-confirmation-session">
        <SessionStateLabel session={session} showWorkingElapsedTime />
        <strong title={session.title}>{session.title}</strong>
      </div>
      {showsWaitingTodos || showsDoneTodos ? (
        <div
          aria-label="To-dos"
          className="session-close-confirmation-running session-close-confirmation-todos"
          role="group"
          tabIndex={0}
        >
          <ul>
            {todos.map((todo, index) => (
              <li key={`${todo.since}-${String(index)}`}>
                <span>{todo.title}</span>
              </li>
            ))}
          </ul>
        </div>
      ) : null}
      {/* The copy of the other states does not say that closing stops a running turn. */}
      {session.category !== 'in_progress' &&
      session.activityStatus === 'working' &&
      session.canOpenInTerminal !== false ? (
        <p className="session-close-confirmation-still-working">
          It is still working too. Closing also stops the work in progress.
        </p>
      ) : null}
      {runningWork === undefined ? null : (
        <>
          {isStopped || runningCount === 0 ? null : (
            <p>
              {runningCount === 1
                ? 'This is still running too. Closing also stops it.'
                : 'These are still running too. Closing also stops them.'}
            </p>
          )}
          <RunningWork onRetry={onRetry} session={session} work={runningWork} />
        </>
      )}
      {children.length === 0 ? null : (
        <fieldset className="session-close-confirmation-children">
          <legend>Living child sessions</legend>
          <ul>
            {children.map((child) => (
              <li key={child.id}>
                <strong title={child.title}>{child.title}</strong>
                <span>{child.category.replaceAll('_', ' ')}</span>
              </li>
            ))}
          </ul>
          <label>
            <input
              checked={closeChildren === true}
              name="session-close-children"
              onChange={() => {
                setCloseChildren(true)
              }}
              type="radio"
            />
            Close these sessions and their children too
          </label>
          <label>
            <input
              checked={closeChildren === false}
              name="session-close-children"
              onChange={() => {
                setCloseChildren(false)
              }}
              type="radio"
            />
            Leave them running
          </label>
        </fieldset>
      )}
      {mobile ? null : (
        <p className="session-close-confirmation-shortcuts">
          ↵ {copy.confirmLabel} · Esc Cancel
        </p>
      )}
    </ConfirmDialog>
  )
}
