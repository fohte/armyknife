import { getPendingCritReviewUrl } from '#components/conversation-crit-url'
import {
  isNewIssueDraft,
  kindLabel,
  type ReviewDocumentSummariesState,
  shortTargetLabel,
} from '#components/review-document-summary'
import { getSessionPullRequests } from '#components/session-pull-request-utils'
import type {
  BackgroundTask,
  ChatItem,
  Rest,
  Session,
  ToolOperation,
  UntilDoneTarget,
} from '#types'

// What the band shows in place of the dot of a running turn.
export type ConversationStatusBandMark =
  'waiting' | 'needs-action' | 'error' | 'later' | 'done'

type ConversationStatusBandStateKind =
  | 'working'
  | 'resting'
  | 'compacting'
  | 'background-tasks'
  | 'crit-review'
  | 'draft-review'
  | 'question'
  | 'permission'
  | 'waiting'
  | 'proposal'
  | 'todo'
  | 'plan'
  // Not `review`, whose class name the crit and draft bands use.
  | 'stopped-review'
  | 'stopped'
  | 'error'
  | 'later'

type ConversationStatusBandStateBase = {
  detail: string | null
  // Set on the compacting band, unless the session is running, and on the Later
  // band of a session that stopped on an error.
  mark?: ConversationStatusBandMark
  // Set when the waiting band is drawn from what the session waits for.
  targets?: readonly UntilDoneTarget[]
  // Set on the resting band.
  rest?: Rest
}

export type ConversationStatusBandState =
  | (ConversationStatusBandStateBase & {
      kind: 'compacting'
      detail: null
      startedAt: string
      estimateSeconds?: number
    })
  | (ConversationStatusBandStateBase & {
      kind: Exclude<ConversationStatusBandStateKind, 'compacting'>
    })

// What a session that stopped for the user is named after. Other kinds keep the
// waiting band.
type StoppedBandKind = Exclude<ConversationStatusBandStateKind, 'compacting'>

const stoppedBandKinds: Partial<Record<string, StoppedBandKind>> = {
  Proposal: 'proposal',
  Todo: 'todo',
  Review: 'stopped-review',
  Stopped: 'stopped',
  Error: 'error',
}

function compactingMark({
  category,
  kind,
}: Session): ConversationStatusBandMark | undefined {
  if (category === 'needs_action') {
    return kind === 'Error' ? 'error' : 'needs-action'
  }
  if (category === 'waiting') return 'waiting'
  if (category === 'later') return kind === 'Error' ? 'error' : 'later'
  if (category === 'done') return 'done'
  return undefined
}

function pendingQuestion(messages: readonly ChatItem[]) {
  return [...messages]
    .reverse()
    .find(
      (message) =>
        message.type === 'question' &&
        message.cancelled !== true &&
        message.questions.some((question) => question.answer === null),
    )
}

function pendingPermission(messages: readonly ChatItem[]) {
  return [...messages]
    .reverse()
    .find((message) => message.type === 'permission')
}

function critReviewDetail(session: Session) {
  const pullRequests = getSessionPullRequests(session)
  const pullRequest = pullRequests[0]
  return pullRequest === undefined
    ? 'crit'
    : `crit · PR #${String(pullRequest.number)}`
}

function draftReviewDetail(
  count: number,
  state: ReviewDocumentSummariesState | null,
) {
  const countLabel = `${String(count)} ${count === 1 ? 'draft' : 'drafts'}`
  if (state?.status === 'unavailable') {
    return `${countLabel} · Draft details are unavailable`
  }
  const summaries = state?.summaries ?? []
  const [first] = summaries
  // A list that is still reloading lacks the drafts opened after it was loaded.
  if (first === undefined || summaries.length !== count) return countLabel
  if (count === 1) {
    const kind = kindLabel(first)
    const target = shortTargetLabel(first)
    return target === '' || target === kind ? kind : `${kind} · ${target}`
  }
  const { repository } = first.target
  if (
    repository !== undefined &&
    summaries.every(
      (summary) =>
        isNewIssueDraft(summary) && summary.target.repository === repository,
    )
  ) {
    return `${String(count)} new issues · ${repository}`
  }
  return `${countLabel} · ${[...new Set(summaries.map(kindLabel))].join(', ')}`
}

export function getConversationStatusBandState({
  session,
  messages,
  backgroundTasks,
  activeTool,
  reviewDocumentSummaries = null,
}: {
  session: Session
  messages: readonly ChatItem[]
  backgroundTasks: readonly BackgroundTask[]
  activeTool?: ToolOperation & { rest?: Rest }
  reviewDocumentSummaries?: ReviewDocumentSummariesState | null
}): ConversationStatusBandState | null {
  const compactingStartedAt = session.compactingStartedAt
  const isWaitingForBackgroundTasks = session.waitingForBackgroundTasks === true
  const isWaitingForUser = session.category === 'needs_action'
  const isWaitingForExternalWork =
    session.category === 'waiting' && session.activityStatus === 'waiting'
  const isWorking = session.category === 'in_progress'

  if (
    compactingStartedAt !== undefined &&
    !(isWorking && activeTool !== undefined)
  ) {
    const mark = compactingMark(session)
    return {
      kind: 'compacting',
      detail: null,
      startedAt: compactingStartedAt,
      ...(session.compactionEstimateSeconds === undefined
        ? {}
        : { estimateSeconds: session.compactionEstimateSeconds }),
      ...(mark === undefined ? {} : { mark }),
    }
  }
  if (isWaitingForUser) {
    // A plan awaits approval on a permission card, but is named after the plan.
    if (session.kind === 'Plan') {
      return { kind: 'plan', detail: session.preview }
    }
    const question = pendingQuestion(messages)
    if (question?.type === 'question') {
      return {
        kind: 'question',
        detail:
          question.questions.find((prompt) => prompt.answer === null)
            ?.question ?? null,
      }
    }
    const permission = pendingPermission(messages)
    if (permission?.type === 'permission') {
      return {
        kind: 'permission',
        detail: `${permission.tool.toLowerCase() === 'exec' ? 'Bash' : permission.tool}  ${permission.command ?? permission.description}`,
      }
    }
    // The card is missing while the conversation is still loading.
    if (session.kind === 'Question') {
      return { kind: 'question', detail: session.preview }
    }
    if (session.kind === 'Approve') {
      return { kind: 'permission', detail: session.preview }
    }
  }
  const draftCount = session.reviewDocumentIds?.length ?? 0
  if (draftCount > 0) {
    const critDetail =
      isWaitingForUser && getPendingCritReviewUrl(session) !== null
        ? ` · ${critReviewDetail(session)}`
        : ''
    return {
      kind: 'draft-review',
      detail: `${draftReviewDetail(draftCount, reviewDocumentSummaries)}${critDetail}`,
    }
  }
  if (isWorking) {
    const rest = activeTool?.rest
    return rest === undefined
      ? { kind: 'working', detail: null }
      : { kind: 'resting', detail: null, rest }
  }
  if (isWaitingForUser) {
    if (getPendingCritReviewUrl(session) !== null) {
      return {
        kind: 'crit-review',
        detail: critReviewDetail(session),
      }
    }
    return {
      kind: stoppedBandKinds[session.kind ?? 'Stopped'] ?? 'waiting',
      detail: session.waitingReason ?? session.preview,
    }
  }
  if (session.category === 'later') {
    return isWaitingForBackgroundTasks || backgroundTasks.length > 0
      ? {
          kind: 'later',
          detail: session.waitingReason ?? session.preview,
          ...(session.kind === 'Error' ? { mark: 'error' as const } : {}),
        }
      : null
  }

  const targets = session.agentWait?.targets ?? []

  if (isWaitingForBackgroundTasks && !isWaitingForExternalWork) {
    return {
      kind: 'background-tasks',
      detail:
        backgroundTasks[0]?.description ?? session.task?.title ?? session.title,
    }
  }

  if (isWaitingForExternalWork) {
    return {
      kind: 'waiting',
      detail: session.waitingReason ?? session.preview,
      ...(targets.length === 0 ? {} : { targets }),
    }
  }

  return null
}

export type RunningWorkGroup = {
  label: string
  tasks: readonly BackgroundTask[]
}

export function groupRunningWork(
  backgroundTasks: readonly BackgroundTask[],
): RunningWorkGroup[] {
  const kinds = [
    ['Background tasks', 'background_task'],
    ['Subagents', 'subagent'],
  ] as const
  return kinds.flatMap(([name, kind]) => {
    const tasks = backgroundTasks.filter((task) => task.kind === kind)
    return tasks.length === 0
      ? []
      : [{ label: `${name} (${String(tasks.length)})`, tasks }]
  })
}

export function namedRunningWork(groups: readonly RunningWorkGroup[]) {
  return groups.map(({ label }) => label).join(' · ')
}
