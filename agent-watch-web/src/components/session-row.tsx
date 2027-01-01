import '@vscode/codicons/dist/codicon.css'
import '#components/session-row.css'

import { memo } from 'react'

import { formatSessionAge } from '#components/format-session-age'
import { BranchLabel, RepositoryLabel } from '#components/repository-label'
import { useSessionElapsedStartedAt } from '#components/session-elapsed-context'
import { SessionStatus } from '#components/session-status'
import { VibeIndicator } from '#components/vibe-indicator'
import { getPageClockTime } from '#page-clock'
import { formatLinkedTaskCount } from '#session-task-count'
import type { Session, SessionTask } from '#types'
import {
  isUntilDoneChangesRequested,
  shouldShowUntilDoneResultPreview,
  untilDoneResultPreview,
} from '#until-done-presentation'
import { useLiveElapsedOffsetSeconds } from '#use-live-elapsed-offset-seconds'
import { usePageClockTime } from '#use-page-clock-time'
import { vibeModeRowMarkLabel } from '#vibe-mode'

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
      | 'workTypeDisplay'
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
  density?: 'full' | 'compact'
  isMobile?: boolean
  showAge?: boolean
  showStatus?: boolean
  showRole?: boolean
  showEmptyTask?: boolean
  showEmptyRepo?: boolean
  metaSuffix?: string
  // Chosen in a list that takes several, such as what to wait for.
  picked?: boolean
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
      <span className="session-age">{formatSessionAge(elapsedSeconds)}</span>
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
      {formatSessionAge(elapsedSeconds + elapsedOffsetSeconds)}
    </span>
  )
}

function taskReference(task: SessionTask) {
  return `${task.priority === null ? '—' : `P${String(task.priority)}`} tq-${String(task.number)}`
}

export const SessionRow = memo(function SessionRow({
  session,
  density = 'full',
  isMobile = false,
  showAge = true,
  showStatus = true,
  showRole = true,
  showEmptyTask = true,
  showEmptyRepo = true,
  metaSuffix,
  picked = false,
}: SessionRowProps) {
  const roleName = session.workType?.trim() ?? ''
  const roleLabel = roleName.length === 0 ? 'No role' : roleName
  const roleDisplay = session.workTypeDisplay ?? null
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
  const todoLaterPreview =
    (session.todoLaterCount ?? 0) > 0 && !isMobile
      ? ['To-do · later', session.todoLaterTitle]
          .filter(
            (part) => part !== null && part !== undefined && part.length > 0,
          )
          .join(' · ')
      : null
  const waitingReasonPreview =
    session.category === 'waiting' ? session.waitingReason : null
  const livePreview =
    critReviewReason ?? waitingReasonPreview ?? session.preview ?? null
  const primaryPreview = untilDonePreview ?? livePreview
  const showsUntilDonePreview = untilDonePreview !== null
  const showsChangesRequested =
    showsUntilDonePreview &&
    untilDoneResult !== undefined &&
    isUntilDoneChangesRequested(untilDoneResult)
  const rowPreview = [primaryPreview, todoLaterPreview]
    .filter((part): part is string => part !== null && part.length > 0)
    .join(' · ')
  const showMetaLine =
    showRole ||
    session.engine !== undefined ||
    showTask ||
    (metaSuffix !== undefined && metaSuffix.length > 0) ||
    picked

  return (
    <div
      className={`session-row-content density-${density}${isMobile ? ' is-mobile' : ''}${showStatus ? '' : ' without-status'}`}
      data-session-row-content=""
    >
      {showStatus ? <SessionStatus session={session} /> : null}
      <span className="session-content">
        <span className="session-title-line">
          <span
            className={`session-title${session.unread === true ? ' is-unread' : ''}`}
            title={session.title}
          >
            {session.title}
          </span>
          {session.vibeMode === undefined ? null : (
            <VibeIndicator
              mode={session.vibeMode}
              label={vibeModeRowMarkLabel(session.vibeMode)}
            />
          )}
          {showAge ? (
            <SessionAge
              elapsedSeconds={session.elapsedSeconds}
              sessionId={session.id}
            />
          ) : null}
        </span>
        {!isCompact && rowPreview.length > 0 ? (
          <span
            className="session-preview"
            data-until-done-outcome={
              showsUntilDonePreview
                ? session.untilDoneResult?.outcome
                : undefined
            }
            data-until-done-changes-requested={
              showsChangesRequested ? 'true' : undefined
            }
          >
            {rowPreview}
          </span>
        ) : null}
        {showMetaLine ? (
          <span className="session-meta-line">
            {showRole ? (
              roleDisplay === null ? (
                // Keeps the engine and task aligned with rows that have an icon.
                <span className="session-role-icon" aria-hidden="true" />
              ) : (
                <span
                  className="session-role-icon"
                  role="img"
                  aria-label={roleLabel}
                  title={roleLabel}
                  style={{ color: roleDisplay.color ?? undefined }}
                >
                  <span
                    className={`codicon codicon-${roleDisplay.icon}`}
                    aria-hidden="true"
                  />
                </span>
              )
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
            {picked ? (
              <span className="session-row-picked" aria-hidden="true">
                ✓
              </span>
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
