import '#components/waiting-targets-band.css'
import '#components/reference-link.css'

import { Button } from '@fohte/ui/button'
import { Check, Diff, Hourglass, X } from 'lucide-react'
import { Fragment, useId, useState } from 'react'

import { useBackgroundTaskElapsedSeconds } from '#components/background-task-elapsed-context'
import {
  groupRunningWork,
  namedRunningWork,
} from '#components/conversation-status-band-state'
import { formatElapsedTime } from '#components/format-elapsed-time'
import {
  issueStates,
  pullRequestStates,
  taskStates,
  unknownGithubState,
  unknownTaskState,
} from '#components/item-reference-state'
import { ReferenceIcon, type ReferenceState } from '#components/reference-icon'
import type { BackgroundTask, UntilDoneTarget } from '#types'
import {
  untilDoneTargetHref,
  untilDoneTargetReference,
  untilDoneTargetRepository,
} from '#until-done-presentation'

// How a target settled without meeting what it was waited for, if it did.
function failure(target: UntilDoneTarget) {
  if (target.condition === 'changes_requested') return 'Changes requested'
  if (target.state !== 'failed') return null
  // Only a pull request can be closed without merging.
  return target.kind === 'github_pull_request' &&
    target.condition !== 'not_found'
    ? 'Closed without merging'
    : 'Not found'
}

function conditionLabels(target: UntilDoneTarget) {
  if (target.kind === 'tq_task') {
    return { waiting: 'Waiting for completion', done: 'Completed' }
  }
  if (target.kind === 'github_issue') {
    return { waiting: 'Waiting for close', done: 'Closed' }
  }
  return target.condition === 'approved'
    ? { waiting: 'Waiting for approval', done: 'Approved' }
    : { waiting: 'Waiting for merge', done: 'Merged' }
}

function waitLabel(target: UntilDoneTarget) {
  const failed = failure(target)
  if (failed !== null) return failed
  const labels = conditionLabels(target)
  return target.state === 'waiting' ? labels.waiting : labels.done
}

function targetState(target: UntilDoneTarget): ReferenceState {
  const failed = failure(target)
  if (failed === 'Not found') {
    return target.kind === 'tq_task' ? unknownTaskState : unknownGithubState
  }
  const done = target.state === 'resolved' && failed === null
  if (target.kind === 'tq_task') {
    return {
      icon: taskStates.todo.icon,
      color: 'var(--aw-color-neutral)',
      label: done ? 'Completed' : 'To do',
    }
  }
  if (target.kind === 'github_issue') {
    return done ? issueStates.closed : issueStates.open
  }
  if (failed === 'Closed without merging') return pullRequestStates.closed
  return done && target.condition !== 'approved'
    ? pullRequestStates.merged
    : pullRequestStates.open
}

function TargetLink({
  target,
  isMuted = false,
}: {
  target: UntilDoneTarget
  isMuted?: boolean
}) {
  const state = targetState(target)
  const reference = untilDoneTargetReference(target)
  const repository = untilDoneTargetRepository(target)
  const identifier =
    repository === null
      ? reference
      : reference.replace(/^(?:PR|issue) /, repository)
  return (
    <a
      className={`reference-link waiting-targets-band-link${isMuted ? ' is-muted' : ''}`}
      href={untilDoneTargetHref(target)}
      target="_blank"
      rel="noopener noreferrer"
    >
      <ReferenceIcon
        className="reference-link-icon"
        path={state.icon}
        color={state.color}
        label={state.label}
      />
      <span className="reference-link-identifier">{identifier}</span>
      {/* The title of a target that was never looked up is its short identifier. */}
      {target.title === identifier ? null : ` ${target.title}`}
    </a>
  )
}

function Separator() {
  return (
    <span className="waiting-targets-band-separator" aria-hidden="true">
      ·
    </span>
  )
}

function TaskRow({ task }: { task: BackgroundTask }) {
  const elapsedSeconds = useBackgroundTaskElapsedSeconds(task.elapsedSeconds)
  return (
    <li>
      {task.description} <Separator />{' '}
      <span className="waiting-targets-band-task-time">
        {formatElapsedTime(elapsedSeconds)}
      </span>
    </li>
  )
}

export function WaitingTargetsBand({
  targets,
  backgroundTasks = [],
  isMobile = false,
  defaultExpanded = false,
}: {
  targets: readonly UntilDoneTarget[]
  backgroundTasks?: readonly BackgroundTask[]
  isMobile?: boolean
  defaultExpanded?: boolean
}) {
  const [isExpanded, setIsExpanded] = useState(defaultExpanded)
  const listId = useId()
  const remaining = targets.filter((target) => target.state === 'waiting')
  const allDone = remaining.length === 0
  const failed = allDone
    ? targets.find((target) => failure(target) !== null)
    : undefined
  // The second line leads with what is still waited on, or else with a failure if there is one.
  const linked = !allDone
    ? remaining
    : failed === undefined
      ? targets
      : [failed, ...targets.filter((target) => target !== failed)]
  const next = linked[0]
  const many = targets.length > 1
  const single = many ? undefined : next
  const work = groupRunningWork(backgroundTasks)
  const hasTasks = work.length > 0
  const taskCount = namedRunningWork(work)
  // The phone has no room for both counts on the first line.
  const countsBelow = isMobile && work.length > 1
  const canOpen = many || hasTasks
  const isOpen = canOpen && isExpanded
  const progress = `${String(targets.length - remaining.length)} of ${String(targets.length)} done`
  const HeadIcon = !allDone
    ? Hourglass
    : failed === undefined
      ? Check
      : failed.condition === 'changes_requested'
        ? Diff
        : X
  const resumes = allDone ? 'Resuming automatically' : 'Resumes automatically'
  // The mobile head has no room for the resume note next to a task count, or a progress while still waiting.
  const resumesInHead = !isMobile || (!hasTasks && (!many || allDone))

  return (
    <section
      className={`waiting-targets-band${isMobile ? ' is-mobile' : ''}`}
      aria-label="Conversation status"
      role="status"
    >
      <div className="waiting-targets-band-row">
        <div className="waiting-targets-band-copy">
          <div className="waiting-targets-band-head">
            <HeadIcon
              className={
                !allDone ? '' : failed === undefined ? 'is-done' : 'is-failed'
              }
              aria-hidden="true"
              size={isMobile ? 16 : 14}
            />
            <strong
              className={
                single !== undefined && failure(single) !== null
                  ? 'is-failed'
                  : undefined
              }
            >
              {single !== undefined
                ? waitLabel(single)
                : allDone
                  ? progress
                  : 'Waiting'}
            </strong>
            {many && !allDone ? (
              <>
                <Separator />
                <span className="waiting-targets-band-progress">
                  {progress}
                </span>
              </>
            ) : null}
            {resumesInHead ? (
              <>
                <Separator />
                <span className="waiting-targets-band-resumes">{resumes}</span>
              </>
            ) : null}
            {hasTasks && !countsBelow ? (
              <>
                <Separator />
                <span className="waiting-targets-band-task-count">
                  {taskCount}
                </span>
              </>
            ) : null}
          </div>
          {countsBelow ? (
            <div className="waiting-targets-band-task-count is-below">
              {taskCount}
            </div>
          ) : null}
          {(many && isOpen) || next === undefined ? null : (
            <div className="waiting-targets-band-next">
              <TargetLink target={next} />
              {linked.length > 1 ? (
                <span className="waiting-targets-band-more">
                  {`+${String(linked.length - 1)}`}
                </span>
              ) : null}
            </div>
          )}
        </div>
        {canOpen ? (
          <Button
            className="waiting-targets-band-toggle"
            type="button"
            variant="plain"
            aria-label={
              many
                ? 'Show everything this session waits for'
                : 'Show what is running'
            }
            aria-expanded={isOpen}
            aria-controls={listId}
            onClick={() => {
              setIsExpanded((expanded) => !expanded)
            }}
          >
            {isOpen ? '▾' : '▸'}
          </Button>
        ) : null}
      </div>
      {isOpen ? (
        <div id={listId}>
          {many ? (
            <ul className="waiting-targets-band-list">
              {targets.map((target, index) => (
                // One pull request can be waited on for its merge and its approval.
                <li key={`${target.id} ${String(index)}`}>
                  <span className="waiting-targets-band-item">
                    <TargetLink
                      target={target}
                      isMuted={target.state !== 'waiting'}
                    />
                  </span>
                  {isMobile ? null : <Separator />}
                  <span
                    className={`waiting-targets-band-wait${failure(target) !== null ? ' is-failed' : target.state === 'resolved' ? ' is-done' : ''}`}
                  >
                    {waitLabel(target)}
                  </span>
                </li>
              ))}
            </ul>
          ) : null}
          {hasTasks ? (
            <div className="waiting-targets-band-tasks">
              {work.map(({ label, tasks }) => (
                <Fragment key={label}>
                  {many || work.length > 1 ? (
                    <p className="waiting-targets-band-tasks-head">{label}</p>
                  ) : null}
                  <ul>
                    {tasks.map((task) => (
                      <TaskRow key={task.id} task={task} />
                    ))}
                  </ul>
                </Fragment>
              ))}
            </div>
          ) : null}
          {resumesInHead ? null : (
            <p className="waiting-targets-band-foot">
              {many && !allDone ? `${resumes} when all are done` : resumes}
            </p>
          )}
        </div>
      ) : null}
    </section>
  )
}
