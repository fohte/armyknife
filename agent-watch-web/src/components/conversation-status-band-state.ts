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
  Session,
  ToolOperation,
  UntilDoneTarget,
} from '#types'

export type ConversationStatusBandState = {
  kind:
    | 'working'
    | 'compacting'
    | 'background-tasks'
    | 'crit-review'
    | 'draft-review'
    | 'question'
    | 'permission'
    | 'waiting'
  detail: string | null
  // Set when the waiting band is drawn from what the session waits for.
  targets?: readonly UntilDoneTarget[]
}

// Returns undefined when the band with the agent's note is to be shown instead.
function presentableWaitTargets(
  session: Session,
  backgroundTasks: readonly BackgroundTask[],
) {
  const targets = session.agentWait?.targets ?? []
  return targets.length > 0 && backgroundTasks.length === 0
    ? targets
    : undefined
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
  activeTool?: ToolOperation
  reviewDocumentSummaries?: ReviewDocumentSummariesState | null
}): ConversationStatusBandState | null {
  const isCompacting = session.isCompacting === true
  const isWaitingForBackgroundTasks = session.waitingForBackgroundTasks === true
  const isWaitingForUser = session.category === 'needs_action'
  const isWaitingForExternalWork =
    (session.category === 'waiting' || session.category === 'in_progress') &&
    session.activityStatus === 'waiting'
  const isWorking =
    session.category === 'in_progress' &&
    !isWaitingForBackgroundTasks &&
    (session.activityStatus === 'working' || session.activityStatus == null)

  if (isCompacting && !(isWorking && activeTool !== undefined)) {
    return { kind: 'compacting', detail: null }
  }
  if (isWaitingForUser) {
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
  if (isWorking) return { kind: 'working', detail: null }
  if (isWaitingForUser) {
    if (getPendingCritReviewUrl(session) !== null) {
      return {
        kind: 'crit-review',
        detail: critReviewDetail(session),
      }
    }
    return {
      kind: 'waiting',
      detail: session.waitingReason ?? session.preview,
    }
  }

  if (isWaitingForBackgroundTasks) {
    return {
      kind: 'background-tasks',
      detail:
        backgroundTasks[0]?.description ?? session.task?.title ?? session.title,
    }
  }

  if (isWaitingForExternalWork) {
    const targets = presentableWaitTargets(session, backgroundTasks)
    return {
      kind: 'waiting',
      detail: session.waitingReason ?? session.preview,
      ...(targets === undefined ? {} : { targets }),
    }
  }

  return null
}

export type RunningWorkGroup = {
  label: string
  tasks: readonly BackgroundTask[]
}

// Kinds with nothing running are left out.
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
