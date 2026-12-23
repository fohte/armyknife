import {
  ciStateClass,
  currentBranchFirst,
} from '#components/session-pull-request-utils'
import { sessionRowStatusClassName } from '#session-row-status'
import type {
  BackgroundTask,
  PullRequest,
  SessionTask,
  SessionTreeNode,
} from '#types'

export type SessionInfoDotGroup = {
  name: string
  dots: readonly { key: string; className: string }[]
}

// One dot per open row of the session info, in its order and colors.
export function getSessionInfoDotGroups({
  pullRequests,
  backgroundTasks,
  tasks,
  treeSessions,
}: {
  pullRequests: readonly PullRequest[]
  backgroundTasks: readonly BackgroundTask[]
  tasks: readonly SessionTask[]
  // Only the sessions the tree shows.
  treeSessions: readonly SessionTreeNode[]
}): readonly SessionInfoDotGroup[] {
  return [
    {
      name: 'Pull requests',
      dots: currentBranchFirst(
        pullRequests.filter(({ state }) => state === 'Open'),
      ).map((pullRequest) => ({
        key: `${pullRequest.owner ?? ''}/${pullRequest.repo ?? ''}#${String(pullRequest.number)}`,
        className: `session-pr-ci-dot ${ciStateClass(pullRequest.ciState)}`,
      })),
    },
    {
      name: 'Running',
      dots: [
        ...backgroundTasks.filter(({ kind }) => kind === 'subagent'),
        ...backgroundTasks.filter(({ kind }) => kind === 'background_task'),
      ].map(({ id }) => ({ key: id, className: 'session-info-mark' })),
    },
    {
      name: 'Tasks',
      dots: tasks
        .filter(({ isClosed }) => isClosed !== true)
        .map(({ id }) => ({ key: id, className: 'session-info-mark' })),
    },
    {
      name: 'Tree',
      dots: treeSessions.map((session) => ({
        key: session.id,
        className: sessionRowStatusClassName(session),
      })),
    },
  ].filter(({ dots }) => dots.length > 0)
}
