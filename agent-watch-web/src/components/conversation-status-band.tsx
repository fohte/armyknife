import '#components/conversation-status-band.css'

import { Button } from '@fohte/ui/button'
import { Check, Hourglass } from 'lucide-react'
import { type ReactNode, useId, useState } from 'react'

import {
  RestingDescription,
  RestingSummary,
} from '#components/conversation-status-band-resting'
import {
  BackgroundTaskElapsedTime,
  RunningWorkCounts,
  RunningWorkDetails,
} from '#components/conversation-status-band-running-work'
import {
  type ConversationStatusBandMark,
  type ConversationStatusBandState,
  groupRunningWork,
  namedRunningWork,
} from '#components/conversation-status-band-state'
import { formatElapsedTime } from '#components/format-elapsed-time'
import { MarkdownMessage } from '#components/markdown-message'
import { ReferenceWriter } from '#components/markdown-reference-links'
import { WaitingTargetsBand } from '#components/waiting-targets-band'
import { WorkingElapsedTime } from '#components/working-elapsed-time'
import type { BackgroundTask, ToolOperation } from '#types'
import { useLiveElapsedOffsetSeconds } from '#use-live-elapsed-offset-seconds'

type ConversationStatusBandProps = {
  state: ConversationStatusBandState | null
  elapsedSeconds: number
  sessionId?: string | undefined
  activeTool: ToolOperation | undefined
  backgroundTasks: readonly BackgroundTask[]
  restartPending?: boolean
  isMobile?: boolean
  defaultExpanded?: boolean
  defaultBackgroundTasksExpanded?: boolean
  onReviewInCrit?: () => void
  onOpenDrafts?: () => void
  onReturnToCard?: () => void
}

const statusLabels: Record<ConversationStatusBandState['kind'], string> = {
  working: 'Working',
  resting: 'Resting',
  compacting: 'Compacting',
  'background-tasks': 'Background tasks',
  'crit-review': 'Waiting for your review',
  'draft-review': 'Waiting for your review',
  question: 'Question',
  permission: 'Permission',
  waiting: 'Waiting',
  proposal: 'Proposal',
  todo: 'To-do',
  plan: 'Plan',
  'stopped-review': 'Review',
  stopped: 'Stopped',
  error: 'Error',
  later: 'Later',
}

// A band absent here has the dot of a running turn, which `is-warning` turns
// into a yellow square.
const statusMarks: Partial<
  Record<ConversationStatusBandState['kind'], ConversationStatusBandMark>
> = {
  resting: 'waiting',
  'background-tasks': 'waiting',
  waiting: 'waiting',
  proposal: 'needs-action',
  todo: 'needs-action',
  'stopped-review': 'needs-action',
  stopped: 'needs-action',
  error: 'error',
  later: 'later',
}

// The bands whose detail is what the agent wrote when it stopped.
const reasonKinds: ReadonlySet<ConversationStatusBandState['kind']> = new Set([
  'waiting',
  'proposal',
  'todo',
  'stopped-review',
  'stopped',
  'error',
  'later',
])

export function ConversationStatusBand({
  state,
  elapsedSeconds,
  sessionId,
  activeTool,
  backgroundTasks,
  restartPending = false,
  isMobile = false,
  defaultExpanded = false,
  defaultBackgroundTasksExpanded = false,
  onReviewInCrit,
  onOpenDrafts,
  onReturnToCard,
}: ConversationStatusBandProps) {
  const [isExpanded, setIsExpanded] = useState(defaultExpanded)
  const detailsId = useId()
  const labelId = useId()
  const compactingStartedAt =
    state?.kind === 'compacting' ? Date.parse(state.startedAt) : null
  const compactingElapsedOffsetSeconds = useLiveElapsedOffsetSeconds(
    compactingStartedAt === null || Number.isNaN(compactingStartedAt)
      ? null
      : compactingStartedAt,
  )
  if (state === null) return null
  if (state.targets !== undefined) {
    return (
      <WaitingTargetsBand
        targets={state.targets}
        backgroundTasks={backgroundTasks}
        isMobile={isMobile}
        defaultExpanded={defaultExpanded}
      />
    )
  }

  const isReview = state.kind === 'crit-review' || state.kind === 'draft-review'
  const isDraftReview = state.kind === 'draft-review'
  // Pressing these returns to their card in the conversation.
  const isCardReturn =
    state.kind === 'question' ||
    state.kind === 'permission' ||
    state.kind === 'plan'
  const isWarning = isReview || isCardReturn
  const showsReason = reasonKinds.has(state.kind)
  const mark = state.mark ?? statusMarks[state.kind]
  const workByKind = groupRunningWork(backgroundTasks)
  // A turn shows its running work only while a pending restart waits for it.
  const runningWork =
    showsReason ||
    state.kind === 'compacting' ||
    state.kind === 'background-tasks' ||
    ((state.kind === 'working' || state.kind === 'resting') && restartPending)
      ? workByKind
      : []
  const hasReason = showsReason && state.detail !== null && state.detail !== ''
  // Whether the counts stand where the detail usually does. Between turns, a
  // single kind keeps the usual line, which names the task.
  const countsAsDetail =
    state.kind === 'compacting'
      ? false
      : state.kind === 'background-tasks'
        ? runningWork.length > 1
        : runningWork.length > 0 && !hasReason
  // A reason keeps its place, and the counts follow it.
  const reasonCounts = hasReason ? runningWork : []
  // The phone has no room for both counts next to a reason.
  const countsBelow = isMobile && reasonCounts.length > 1
  const opensRunningWork =
    state.kind === 'compacting'
      ? runningWork.length > 0
      : countsAsDetail || reasonCounts.length > 0
  const compactingElapsedSeconds =
    state.kind === 'compacting' &&
    compactingStartedAt !== null &&
    !Number.isNaN(compactingStartedAt)
      ? compactingElapsedOffsetSeconds
      : 0
  const compactingEstimate =
    state.kind === 'compacting' &&
    state.estimateSeconds !== undefined &&
    compactingElapsedSeconds <= state.estimateSeconds
      ? `/ ~${String(Math.max(1, Math.round(state.estimateSeconds / 60)))}m`
      : null
  const title =
    state.kind === 'working' ? (
      countsAsDetail && isMobile ? (
        statusLabels.working
      ) : (
        <>
          {statusLabels.working} ·{' '}
          <WorkingElapsedTime
            elapsedSeconds={elapsedSeconds}
            sessionId={sessionId}
          />
        </>
      )
    ) : state.kind === 'compacting' ? (
      <>
        {statusLabels.compacting} ·{' '}
        <span className="conversation-status-band-compacting-elapsed">
          {formatElapsedTime(compactingElapsedSeconds)}
        </span>
      </>
    ) : state.kind === 'background-tasks' ? (
      (workByKind[0]?.label ?? statusLabels[state.kind])
    ) : (
      statusLabels[state.kind]
    )
  // Only these bands show prose whose references should be links. A command
  // parsed as Markdown would lose characters such as `**`.
  const hasLinks =
    showsReason ||
    state.kind === 'question' ||
    state.kind === 'plan' ||
    state.kind === 'background-tasks'
  const linkReferences = (text: string) =>
    hasLinks ? <MarkdownMessage asTitle="link">{text}</MarkdownMessage> : text
  const backgroundTaskDetail = (task: BackgroundTask) => (
    <BackgroundTaskDetail
      description={linkReferences(task.description)}
      elapsedSeconds={task.elapsedSeconds}
    />
  )
  const backgroundTask = backgroundTasks[0]
  const backgroundTaskDetails = backgroundTasks.map((task) => ({
    key: `task-${task.id}`,
    content: backgroundTaskDetail(task),
  }))
  const toolName = (tool: string) =>
    tool.toLowerCase() === 'exec' ? 'Bash' : tool
  const activeToolDetail =
    activeTool === undefined
      ? null
      : activeTool.target === undefined || activeTool.target === ''
        ? toolName(activeTool.tool)
        : `${toolName(activeTool.tool)}  ${activeTool.target}`
  const detail =
    state.rest !== undefined ? (
      <RestingSummary rest={state.rest} />
    ) : state.kind === 'working' && activeToolDetail !== null ? (
      activeToolDetail
    ) : state.kind === 'compacting' ? (
      compactingEstimate
    ) : state.kind === 'background-tasks' && backgroundTask !== undefined ? (
      backgroundTaskDetail(backgroundTask)
    ) : state.detail === null || state.detail === '' ? (
      state.detail
    ) : (
      linkReferences(state.detail)
    )
  const hasInlineDetail = detail != null && detail !== ''
  const canPressStatusRow =
    isCardReturn || state.kind !== 'compacting' || opensRunningWork
  const fullDetail =
    state.rest === undefined ? detail : <RestingDescription rest={state.rest} />

  if (isReview) {
    return (
      <section
        className={`conversation-status-band conversation-status-band--review is-waiting is-warning${isMobile ? ' is-mobile' : ''}`}
        aria-label="Conversation status"
        role="status"
      >
        <div className="conversation-status-band-main">
          <div className="conversation-status-band-copy">
            <div className="conversation-status-band-title">
              <span
                className="conversation-status-band-dot"
                aria-hidden="true"
              />
              <strong>{title}</strong>
            </div>
            {detail == null || detail === '' ? null : (
              <p className="conversation-status-band-detail">{detail}</p>
            )}
          </div>
          {backgroundTasks.length > 0 ? (
            <BackgroundTaskDisclosure
              tasks={backgroundTasks}
              defaultOpen={defaultBackgroundTasksExpanded}
            />
          ) : null}
        </div>
        <Button
          className="conversation-status-band-review"
          type="button"
          variant="secondary"
          onClick={isDraftReview ? onOpenDrafts : onReviewInCrit}
        >
          {isDraftReview ? 'Open drafts' : 'Review in crit'}{' '}
          <span aria-hidden="true">→</span>
        </Button>
      </section>
    )
  }

  const expandedDetails =
    state.kind === 'background-tasks' && backgroundTaskDetails.length > 0
      ? backgroundTaskDetails
      : [
          ...(fullDetail == null || fullDetail === ''
            ? []
            : [{ key: 'state-detail', content: fullDetail }]),
          ...backgroundTaskDetails,
        ]
  // The button holds no content, so that the links in the text are not inside it.
  const statusRow = (
    <div
      className={`conversation-status-band-row${canPressStatusRow ? ' is-pressable' : ''}`}
    >
      {canPressStatusRow ? (
        <Button
          className="conversation-status-band-toggle"
          type="button"
          variant="plain"
          aria-labelledby={labelId}
          aria-expanded={isCardReturn ? undefined : isExpanded}
          aria-controls={isCardReturn ? undefined : detailsId}
          onClick={
            isCardReturn
              ? () => onReturnToCard?.()
              : () => {
                  setIsExpanded((expanded) => !expanded)
                }
          }
        />
      ) : null}
      <StatusMark mark={mark} size={isMobile ? 16 : 14} />
      <strong className="conversation-status-band-label" id={labelId}>
        {title}
      </strong>
      {state.kind !== 'compacting' && (hasInlineDetail || countsAsDetail) ? (
        <span className="conversation-status-band-separator" aria-hidden="true">
          ·
        </span>
      ) : null}
      {countsAsDetail ? (
        <RunningWorkCounts
          groups={
            state.kind === 'background-tasks'
              ? runningWork.slice(1)
              : runningWork
          }
        />
      ) : (
        <span
          className={`conversation-status-band-inline-detail${state.kind === 'working' || state.kind === 'permission' || state.kind === 'compacting' ? ' is-monospace' : ''}${state.kind === 'compacting' ? ' conversation-status-band-compacting-estimate' : ''}`}
          aria-hidden={hasInlineDetail ? undefined : true}
        >
          {hasInlineDetail ? detail : null}
        </span>
      )}
      {reasonCounts.length > 0 && !countsBelow ? (
        <>
          <span
            className="conversation-status-band-separator"
            aria-hidden="true"
          >
            ·
          </span>
          <span className="conversation-status-band-reason-counts">
            {namedRunningWork(reasonCounts)}
          </span>
        </>
      ) : null}
      {canPressStatusRow ? (
        <span className="conversation-status-band-chevron" aria-hidden="true">
          {isCardReturn ? '↑' : isExpanded ? '▾' : '▸'}
        </span>
      ) : null}
    </div>
  )

  return (
    <ReferenceWriter.Provider value={sessionId ?? null}>
      <section
        className={`conversation-status-band conversation-status-band--compact conversation-status-band--${state.kind}${showsReason ? ' conversation-status-band--reason' : ''}${mark === 'waiting' || mark === 'done' ? ' has-icon' : ''}${isWarning ? ' is-warning' : ''}${isMobile ? ' is-mobile' : ''}`}
        aria-label="Conversation status"
        role="status"
      >
        {isCardReturn && backgroundTasks.length > 0 ? (
          <div className="conversation-status-band-compact-main">
            {statusRow}
            <BackgroundTaskDisclosure
              tasks={backgroundTasks}
              defaultOpen={defaultBackgroundTasksExpanded}
            />
          </div>
        ) : (
          statusRow
        )}
        {countsBelow ? (
          <p className="conversation-status-band-counts-below">
            {namedRunningWork(reasonCounts)}
          </p>
        ) : null}
        {isExpanded && opensRunningWork ? (
          <RunningWorkDetails
            id={detailsId}
            lead={
              state.kind === 'background-tasks' || state.kind === 'compacting'
                ? null
                : fullDetail
            }
            groups={runningWork}
            describe={linkReferences}
          />
        ) : isExpanded && !isCardReturn && canPressStatusRow ? (
          <div
            className="conversation-status-band-expanded"
            id={detailsId}
            aria-label="Full status details"
          >
            {expandedDetails.map(({ key, content }) => (
              <p key={key}>{content}</p>
            ))}
          </div>
        ) : null}
      </section>
    </ReferenceWriter.Provider>
  )
}

function StatusMark({
  mark,
  size,
}: {
  mark: ConversationStatusBandMark | undefined
  size: number
}) {
  if (mark === 'waiting' || mark === 'done') {
    const Icon = mark === 'waiting' ? Hourglass : Check
    return (
      <Icon
        className={
          mark === 'waiting'
            ? 'conversation-status-band-hourglass'
            : 'conversation-status-band-check'
        }
        aria-hidden="true"
        size={size}
      />
    )
  }
  return (
    <span
      className={`conversation-status-band-dot${mark === undefined ? '' : ` conversation-status-band-dot--${mark}`}`}
      aria-hidden="true"
    />
  )
}

function BackgroundTaskDetail({
  description,
  elapsedSeconds,
}: {
  description: ReactNode
  elapsedSeconds: number
}) {
  return (
    <>
      {description} ·{' '}
      <BackgroundTaskElapsedTime elapsedSeconds={elapsedSeconds} />
    </>
  )
}

function BackgroundTaskDisclosure({
  tasks,
  defaultOpen = false,
}: {
  tasks: readonly BackgroundTask[]
  defaultOpen?: boolean
}) {
  return (
    <details className="conversation-status-band-tasks" open={defaultOpen}>
      <summary>
        <RunningWorkCounts groups={groupRunningWork(tasks)} />
        <span
          className="conversation-status-band-tasks-chevron"
          aria-hidden="true"
        >
          ▾
        </span>
      </summary>
      <BackgroundTaskList tasks={tasks} />
    </details>
  )
}

function BackgroundTaskList({ tasks }: { tasks: readonly BackgroundTask[] }) {
  return (
    <ul>
      {tasks.map((task) => (
        <li key={task.id}>
          <span>{task.description}</span>
          <span>
            <BackgroundTaskElapsedTime elapsedSeconds={task.elapsedSeconds} />
          </span>
        </li>
      ))}
    </ul>
  )
}
