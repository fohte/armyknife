import '@vscode/codicons/dist/codicon.css'
import '#components/session-row.css'

import { memo, type ReactNode } from 'react'

import { formatSessionAge } from '#components/format-session-age'
import { HighlightedText } from '#components/highlighted-text'
import { BranchLabel, RepositoryLabel } from '#components/repository-label'
import { useSessionElapsedStartedAt } from '#components/session-elapsed-context'
import { SessionStatus } from '#components/session-status'
import { VibeIndicator } from '#components/vibe-indicator'
import { getPageClockTime } from '#page-clock'
import type { SearchHit } from '#palette-search'
import { joinMarked, mark, markNumber, plain } from '#search-highlight'
import { matchSessionRow } from '#session-row-match'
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
      | 'project'
      | 'workTypeNavLabel'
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
  // Set on a search result: what the search matched in this session.
  hits?: readonly SearchHit[] | undefined
}

export function SessionAge({
  elapsedSeconds,
  sessionId,
  prefix,
}: {
  elapsedSeconds: number
  sessionId?: string | undefined
  prefix?: ReactNode
}) {
  const startedAt = useSessionElapsedStartedAt(sessionId)
  if (startedAt === null) {
    return (
      <span className="session-age">
        {prefix}
        {formatSessionAge(elapsedSeconds)}
      </span>
    )
  }
  return (
    <LiveSessionAge
      elapsedSeconds={elapsedSeconds}
      startedAt={startedAt}
      prefix={prefix}
    />
  )
}

function LiveSessionAge({
  elapsedSeconds,
  startedAt,
  prefix,
}: {
  elapsedSeconds: number
  startedAt: number
  prefix: ReactNode
}) {
  const elapsedOffsetSeconds = useLiveElapsedOffsetSeconds(startedAt)
  return (
    <span className="session-age">
      {prefix}
      {formatSessionAge(elapsedSeconds + elapsedOffsetSeconds)}
    </span>
  )
}

const NO_HITS: readonly SearchHit[] = []

function taskReference(task: SessionTask, hits: readonly SearchHit[]) {
  const priority = task.priority === null ? '—' : `P${String(task.priority)}`
  return joinMarked([plain(`${priority} tq-`), markNumber(hits, task.number)])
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
  hits = NO_HITS,
}: SessionRowProps) {
  const roleName = session.workType?.trim() ?? ''
  const roleLabel = roleName.length === 0 ? 'No role' : roleName
  const roleDisplay = session.workTypeDisplay ?? null
  const match = hits.length === 0 ? null : matchSessionRow(session, hits)
  const task = match === null ? session.task : match.task
  const reference = task === null ? null : taskReference(task, hits)
  const matchedRole = match?.role ?? null
  const matchedState = match?.state ?? null
  const matchedProject = match?.project ?? null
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
            <HighlightedText marked={mark(hits, session.title)} />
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
              prefix={
                matchedState === null ? null : (
                  <>
                    <HighlightedText marked={mark(hits, matchedState)} />{' '}
                  </>
                )
              }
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
            {matchedRole === null ? null : (
              <>
                <span className="session-matched-role">
                  <HighlightedText marked={mark(hits, matchedRole)} />
                </span>
                <span className="session-meta-separator" aria-hidden="true">
                  ·
                </span>
              </>
            )}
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
                  task === null || reference === null
                    ? undefined
                    : `${reference.text} ${task.title}${linkedTaskCount}`
                }
              >
                {task === null || reference === null ? (
                  '— No task'
                ) : (
                  <>
                    <span className="session-task-reference">
                      <HighlightedText marked={reference} />
                    </span>{' '}
                    <span className="session-task-title">
                      <HighlightedText marked={mark(hits, task.title)} />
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
              {showRepository ? (
                <RepositoryLabel
                  // Remounts when the project comes or goes: the owner-shortening
                  // measurement leaves the project's width out, so it could
                  // stay shortened.
                  key={matchedProject ?? ''}
                  repository={repo}
                  ranges={mark(hits, repo).ranges}
                />
              ) : null}
              {trimmedBranch.length > 0 ? (
                <>
                  <span className="session-branch-separator" aria-hidden="true">
                    ⑂
                  </span>
                  <BranchLabel
                    branch={trimmedBranch}
                    ranges={mark(hits, trimmedBranch).ranges}
                  />
                </>
              ) : null}
              {matchedProject === null ? null : (
                <span className="session-matched-project">
                  · <HighlightedText marked={mark(hits, matchedProject)} />
                </span>
              )}
            </span>
          ) : null
        ) : null}
      </span>
    </div>
  )
})
