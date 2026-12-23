import '#components/session-info.css'

import { PanelRightClose } from 'lucide-react'
import {
  type ReactNode,
  useCallback,
  useEffect,
  useId,
  useRef,
  useState,
} from 'react'
import { flushSync } from 'react-dom'

import { RunningTasksPanel } from '#components/running-tasks-panel'
import { SessionFinishedPullRequests } from '#components/session-finished-pull-requests'
import { SessionTasksPanel } from '#components/session-tasks-panel'
import type { BackgroundTask, PullRequest, SessionTask } from '#types'

const COMPLETED_TASKS_ROW = 'completed-tasks'
const FINISHED_PULL_REQUESTS_ROW = 'finished-pull-requests'

type SessionInfoProps = {
  isMobile: boolean
  sessionId: string
  pullRequests: readonly PullRequest[]
  repo: string
  // The header renders the pull request rows here, as it owns the merge state.
  onPullRequestListTarget: (target: HTMLDivElement | null) => void
  backgroundTasks: readonly BackgroundTask[]
  tasks: readonly SessionTask[]
  primaryTaskId: string | null
  onMakePrimary?: (taskId: string) => Promise<boolean>
  tree: { count: number | null; content: ReactNode } | null
  revealTasks?: boolean
  onTasksRevealed?: () => void
  // Unused on the phone, whose sheet has its own close button.
  onClose: () => void
}

export function SessionInfo({
  isMobile,
  sessionId,
  pullRequests,
  repo,
  onPullRequestListTarget,
  backgroundTasks,
  tasks,
  primaryTaskId,
  onMakePrimary,
  tree,
  revealTasks = false,
  onTasksRevealed,
  onClose,
}: SessionInfoProps) {
  // Only one row is open in the column: the finished pull requests, the
  // completed tasks or one task output.
  const [openRow, setOpenRow] = useState<string | null>(null)
  const tasksRef = useRef<HTMLElement>(null)
  const toggleRow = (row: string) => {
    setOpenRow((current) => (current === row ? null : row))
  }
  const pullRequestCount = pullRequests.length
  const isEmpty =
    pullRequestCount === 0 &&
    backgroundTasks.length === 0 &&
    tasks.length === 0 &&
    tree === null

  const [hasPullRequestList, setHasPullRequestList] = useState(false)
  const attachPullRequestList = useCallback(
    (target: HTMLDivElement | null) => {
      setHasPullRequestList(target !== null)
      onPullRequestListTarget(target)
    },
    [onPullRequestListTarget],
  )
  // The pull request rows arrive one render after their target is attached, and
  // scrolling before that leaves Tasks pushed down by them.
  const awaitsPullRequestRows = pullRequestCount > 0 && !hasPullRequestList

  // tasks.length reruns this once the Tasks section, absent until then, appears.
  useEffect(() => {
    if (!revealTasks || awaitsPullRequestRows || tasksRef.current === null) {
      return
    }
    tasksRef.current.scrollIntoView({ block: 'start' })
    onTasksRevealed?.()
  }, [awaitsPullRequestRows, onTasksRevealed, revealTasks, tasks.length])

  return (
    <aside
      aria-label="Session info"
      className="session-info"
      data-size={isMobile ? 'phone' : 'desktop'}
      id="session-info"
    >
      {isMobile ? null : (
        <button
          className="session-info-close"
          type="button"
          aria-label="Close session info"
          aria-expanded={true}
          aria-controls="session-info"
          title="Close session info"
          onClick={() => {
            flushSync(onClose)
            // This button is gone now, so move focus to its counterpart.
            document
              .querySelector<HTMLElement>('.conversation-session-info-open')
              ?.focus()
          }}
        >
          <PanelRightClose aria-hidden="true" size={15} />
        </button>
      )}
      {isEmpty ? (
        <p className="session-info-empty">No session status items.</p>
      ) : null}
      {pullRequestCount > 0 ? (
        <SessionInfoSection title="Pull requests" count={pullRequestCount}>
          <div ref={attachPullRequestList} />
          <SessionFinishedPullRequests
            pullRequests={pullRequests}
            repo={repo}
            open={openRow === FINISHED_PULL_REQUESTS_ROW}
            onOpen={() => {
              setOpenRow(FINISHED_PULL_REQUESTS_ROW)
            }}
          />
        </SessionInfoSection>
      ) : null}
      {backgroundTasks.length > 0 ? (
        <SessionInfoSection
          title="Running"
          count={backgroundTasks.length}
          countTone="working"
        >
          <RunningTasksPanel
            sessionId={sessionId}
            tasks={backgroundTasks}
            openTaskId={openRow}
            onToggleTask={toggleRow}
          />
        </SessionInfoSection>
      ) : null}
      {tasks.length > 0 ? (
        <SessionInfoSection
          title="Tasks"
          count={tasks.length}
          sectionRef={tasksRef}
        >
          <SessionTasksPanel
            tasks={tasks}
            primaryTaskId={primaryTaskId}
            completedOpen={openRow === COMPLETED_TASKS_ROW}
            onOpenCompleted={() => {
              setOpenRow(COMPLETED_TASKS_ROW)
            }}
            {...(onMakePrimary === undefined ? {} : { onMakePrimary })}
          />
        </SessionInfoSection>
      ) : null}
      {tree === null ? null : (
        <SessionInfoSection title="Tree" count={tree.count}>
          {tree.content}
        </SessionInfoSection>
      )}
    </aside>
  )
}

function SessionInfoSection({
  title,
  count,
  countTone,
  sectionRef,
  children,
}: {
  title: string
  count: number | null
  countTone?: 'working'
  sectionRef?: React.Ref<HTMLElement>
  children: ReactNode
}) {
  const headingId = useId()
  return (
    <section
      aria-labelledby={headingId}
      className="session-info-section"
      ref={sectionRef}
    >
      <h2 id={headingId}>
        {title}{' '}
        {count === null ? null : (
          <span data-tone={countTone}>{String(count)}</span>
        )}
      </h2>
      {children}
    </section>
  )
}
