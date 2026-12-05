import '#components/session-row.css'

import {
  Bug,
  Code2,
  Ellipsis,
  Hourglass,
  Palette,
  Search,
  UsersRound,
  Workflow,
} from 'lucide-react'
import { memo } from 'react'

import { BranchLabel, RepositoryLabel } from '#components/repository-label'
import { useSessionElapsedStartedAt } from '#components/session-elapsed-context'
import { VibeIndicator } from '#components/vibe-indicator'
import { getPageClockTime } from '#page-clock'
import { sessionKindIcon } from '#session-kind-label'
import { formatLinkedTaskCount } from '#session-task-count'
import type { Session, SessionTask } from '#types'
import {
  shouldShowUntilDoneResultPreview,
  untilDoneResultPreview,
} from '#until-done-presentation'
import { useLiveElapsedOffsetSeconds } from '#use-live-elapsed-offset-seconds'
import { usePageClockTime } from '#use-page-clock-time'

export type SessionRowData = Pick<
  Session,
  | 'title'
  | 'category'
  | 'kind'
  | 'elapsedSeconds'
  | 'preview'
  | 'task'
  | 'repo'
  | 'branch'
> &
  Partial<Pick<Session, 'id'>> &
  Partial<
    Pick<
      Session,
      | 'engine'
      | 'workType'
      | 'unread'
      | 'tasks'
      | 'pullRequest'
      | 'vibeMode'
      | 'isWaitingForCritReview'
      | 'waitingReason'
      | 'untilDoneResult'
      | 'untilDoneNeedsAction'
      | 'todoLaterCount'
      | 'todoLaterTitle'
    >
  >

type SessionRowProps = {
  session: SessionRowData
  density?: 'full' | 'compact' | 'compact-phone'
  isMobile?: boolean
  showWaitingReason?: boolean
  showAge?: boolean
  showStatus?: boolean
  showRole?: boolean
  showEmptyTask?: boolean
  showEmptyRepo?: boolean
  metaSuffix?: string
}

function formatElapsedTime(totalSeconds: number) {
  if (totalSeconds < 60) return `${String(totalSeconds)}s`
  const minutes = Math.floor(totalSeconds / 60)
  if (minutes < 60) return `${String(minutes)}m`
  const hours = Math.floor(minutes / 60)
  if (hours < 24) return `${String(hours)}h`
  return `${String(Math.floor(hours / 24))}d`
}

export function SessionAge({
  elapsedSeconds,
  sessionId,
}: {
  elapsedSeconds: number
  sessionId?: string | undefined
}) {
  const startedAt = useSessionElapsedStartedAt(sessionId)
  if (startedAt === null) {
    return (
      <span className="session-age">{formatElapsedTime(elapsedSeconds)}</span>
    )
  }
  return (
    <LiveSessionAge elapsedSeconds={elapsedSeconds} startedAt={startedAt} />
  )
}

function LiveSessionAge({
  elapsedSeconds,
  startedAt,
}: {
  elapsedSeconds: number
  startedAt: number
}) {
  const elapsedOffsetSeconds = useLiveElapsedOffsetSeconds(startedAt)
  return (
    <span className="session-age">
      {formatElapsedTime(elapsedSeconds + elapsedOffsetSeconds)}
    </span>
  )
}

function rolePresentation(workType: string | null | undefined) {
  const role = workType?.trim() ?? ''
  const normalized = role.toLowerCase().replaceAll('_', '-')
  switch (normalized) {
    case 'development':
      return { label: role, Icon: Code2 }
    case 'design':
      return { label: role, Icon: Workflow }
    case 'designer':
      return { label: role, Icon: Palette }
    case 'research':
      return { label: role, Icon: Search }
    case 'debug-flow':
      return { label: role, Icon: Bug }
    case 'pm':
      return { label: role, Icon: UsersRound }
    default:
      return role.length === 0
        ? { label: 'No role', Icon: Ellipsis }
        : { label: role, Icon: Ellipsis }
  }
}

function taskReference(task: SessionTask) {
  return `${task.priority === null ? '—' : `P${String(task.priority)}`} #${String(task.number)}`
}

function statusIcon(session: SessionRowData) {
  if (session.category === 'waiting') {
    return <Hourglass aria-hidden="true" size={14} />
  }
  if (session.category === 'in_progress') {
    return <span className="session-row-working-dot" />
  }
  if (session.category === 'done') return <span aria-hidden="true">✓</span>

  const kind = session.kind ?? 'Stopped'
  const Icon = sessionKindIcon(kind)
  return (
    <Icon
      aria-hidden="true"
      className={`session-row-kind-icon session-row-kind-icon--${kind.toLowerCase()}`}
      size={14}
    />
  )
}

export const SessionRow = memo(function SessionRow({
  session,
  density = 'full',
  isMobile = false,
  showWaitingReason = false,
  showAge = true,
  showStatus = true,
  showRole = true,
  showEmptyTask = true,
  showEmptyRepo = true,
  metaSuffix,
}: SessionRowProps) {
  const role = rolePresentation(session.workType)
  const RoleIcon = role.Icon
  const task = session.task
  const repo = session.repo.trim() || '—'
  const showTask = task !== null || showEmptyTask
  const showRepository = session.repo.trim().length > 0 || showEmptyRepo
  const trimmedBranch = session.branch?.trim() ?? ''
  const isCompact = density !== 'full'
  const linkedTaskCount = isCompact ? formatLinkedTaskCount(session.tasks) : ''
  const critReviewReason =
    session.isWaitingForCritReview === true &&
    session.kind === 'Review' &&
    (session.waitingReason?.trim().length ?? 0) > 0
      ? session.waitingReason
      : null
  const untilDoneResult = session.untilDoneResult
  const resumedUntilDoneResult =
    untilDoneResult?.outcome === 'resumed' ? untilDoneResult : null
  const pageClockSnapshotMs = getPageClockTime()
  const tracksResumedUntilDoneResult =
    resumedUntilDoneResult !== null &&
    shouldShowUntilDoneResultPreview(
      resumedUntilDoneResult,
      session,
      pageClockSnapshotMs,
    )
  const nowMs = usePageClockTime(1_000, 0, tracksResumedUntilDoneResult)
  const untilDoneResultNowMs = tracksResumedUntilDoneResult
    ? nowMs
    : pageClockSnapshotMs
  const untilDonePreview =
    untilDoneResult !== undefined &&
    shouldShowUntilDoneResultPreview(
      untilDoneResult,
      session,
      untilDoneResultNowMs,
    )
      ? untilDoneResultPreview(untilDoneResult)
      : null
  const showUntilDoneResult = untilDonePreview !== null
  const todoLaterPreview =
    (session.todoLaterCount ?? 0) > 0 && !isMobile
      ? ['To-do · later', session.todoLaterTitle]
          .filter(
            (part) => part !== null && part !== undefined && part.length > 0,
          )
          .join(' · ')
      : null
  const waitingReasonPreview =
    session.category === 'waiting' && (density === 'full' || showWaitingReason)
      ? session.waitingReason
      : null
  const livePreview =
    critReviewReason ?? waitingReasonPreview ?? session.preview ?? null
  const primaryPreview = untilDonePreview ?? livePreview
  const showsUntilDonePreview = untilDonePreview !== null
  const rowPreview = [primaryPreview, todoLaterPreview]
    .filter((part): part is string => part !== null && part.length > 0)
    .join(' · ')
  const showPreview =
    density === 'full' || (session.category === 'waiting' && showWaitingReason)
  const showMetaLine =
    showRole ||
    session.engine !== undefined ||
    showTask ||
    (metaSuffix !== undefined && metaSuffix.length > 0)

  return (
    <div
      className={`session-row-content density-${density}${isMobile ? ' is-mobile' : ''}${showStatus ? '' : ' without-status'}`}
      data-session-row-content=""
      data-until-done-outcome={
        showUntilDoneResult ? session.untilDoneResult?.outcome : undefined
      }
    >
      {showStatus ? (
        <span
          className={`session-row-status category-${session.category}`}
          role="img"
          aria-label={
            session.category === 'in_progress'
              ? 'Working'
              : session.category === 'waiting'
                ? 'Waiting'
                : session.category === 'done'
                  ? 'Done'
                  : (session.kind ?? 'Stopped')
          }
          title={
            session.category === 'in_progress'
              ? 'Working'
              : session.category === 'waiting'
                ? 'Waiting'
                : undefined
          }
        >
          {statusIcon(session)}
        </span>
      ) : null}
      <span className="session-content">
        <span className="session-title-line">
          <span
            className={`session-title${session.unread === true ? ' is-unread' : ''}`}
            title={session.title}
          >
            {session.title}
          </span>
          {session.vibeMode === undefined ? null : (
            <VibeIndicator mode={session.vibeMode} />
          )}
          {showAge ? (
            <SessionAge
              elapsedSeconds={session.elapsedSeconds}
              sessionId={session.id}
            />
          ) : null}
        </span>
        {showPreview && rowPreview.length > 0 ? (
          <span
            className="session-preview"
            data-until-done-outcome={
              showsUntilDonePreview
                ? session.untilDoneResult?.outcome
                : undefined
            }
          >
            {rowPreview}
          </span>
        ) : null}
        {showMetaLine ? (
          <span className="session-meta-line">
            {showRole ? (
              <span
                className="session-role-icon"
                role="img"
                aria-label={role.label}
                title={role.label}
              >
                <RoleIcon aria-hidden="true" size={13} />
              </span>
            ) : null}
            {session.engine ? (
              <>
                <span className="session-engine">{session.engine}</span>
                {showTask ? (
                  <span className="session-meta-separator" aria-hidden="true">
                    ·
                  </span>
                ) : null}
              </>
            ) : null}
            {showTask ? (
              <span
                className="session-task"
                title={
                  task === null
                    ? undefined
                    : `${taskReference(task)} ${task.title}${linkedTaskCount}`
                }
              >
                {task === null ? (
                  '— No task'
                ) : (
                  <>
                    <span className="session-task-reference">
                      {taskReference(task)}
                    </span>{' '}
                    <span className="session-task-title">
                      {task.title}
                      {linkedTaskCount}
                    </span>
                  </>
                )}
              </span>
            ) : null}
            {!isCompact && showRepository ? (
              <>
                <span className="session-repo-separator" aria-hidden="true">
                  ·
                </span>
                <RepositoryLabel repository={repo} />
              </>
            ) : null}
            {metaSuffix !== undefined && metaSuffix.length > 0 ? (
              <span className="session-row-meta-suffix">· {metaSuffix}</span>
            ) : null}
          </span>
        ) : null}
        {isCompact ? (
          showRepository || trimmedBranch.length > 0 ? (
            <span className="session-repo-line">
              {showRepository ? <RepositoryLabel repository={repo} /> : null}
              {trimmedBranch.length > 0 ? (
                <>
                  <span className="session-branch-separator" aria-hidden="true">
                    ⑂
                  </span>
                  <BranchLabel branch={trimmedBranch} />
                </>
              ) : null}
            </span>
          ) : null
        ) : null}
      </span>
    </div>
  )
})
