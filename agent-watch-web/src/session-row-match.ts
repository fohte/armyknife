import { matchNumber, matchRanges, type SearchHit } from '#palette-search'
import { sessionRowStatusLabel } from '#session-row-status'
import { getSessionTasks } from '#session-task-utils'
import type { Session, SessionTask } from '#types'

type MatchableSession = Pick<
  Session,
  'title' | 'category' | 'kind' | 'task' | 'repo' | 'branch'
> &
  Partial<Pick<Session, 'tasks' | 'workType' | 'workTypeNavLabel' | 'project'>>

// The fields of a session that are searched, besides its tasks.
export function sessionSearchFields(session: MatchableSession) {
  return {
    title: session.title,
    role: session.workType?.trim(),
    navRole: session.workTypeNavLabel,
    branch: session.branch,
    repo: session.repo,
    project: session.project,
    state: sessionRowStatusLabel(session),
  }
}

function matches(hit: SearchHit, text: string | null | undefined) {
  return (
    text !== null && text !== undefined && matchRanges(hit, text).length > 0
  )
}

export function matchesTask(
  hit: SearchHit,
  task: Pick<SessionTask, 'number' | 'title'>,
) {
  return matchNumber(hit, task.number).length > 0 || matches(hit, task.title)
}

// What a ⌘K result row shows so that the reason it was found is on it: the task,
// and the names of the fields that the row otherwise does not spell out.
export function matchSessionRow(
  session: MatchableSession,
  hits: readonly SearchHit[],
) {
  const { title, role, navRole, branch, repo, project, state } =
    sessionSearchFields(session)
  const isShown = (hit: SearchHit, task: SessionTask | null) =>
    [title, repo, branch].some((text) => matches(hit, text)) ||
    (task !== null && matchesTask(hit, task))

  const onlyInHiddenTasks = hits.filter(
    (hit) =>
      !isShown(hit, session.task) &&
      ![role, navRole, state, project].some((text) => matches(hit, text)),
  )
  const matchCount = (task: SessionTask) =>
    hits.filter((hit) => matchesTask(hit, task)).length
  // The sort is stable, so a tie keeps the listed order.
  const hiddenTask = getSessionTasks(session)
    .filter(
      (task) =>
        task.id !== session.task?.id &&
        onlyInHiddenTasks.some((hit) => matchesTask(hit, task)),
    )
    .toSorted((a, b) => matchCount(b) - matchCount(a))[0]
  const task = hiddenTask ?? session.task

  const unshown = hits.filter((hit) => !isShown(hit, task))
  const ifMatched = (text: string | null | undefined) =>
    unshown.some((hit) => matches(hit, text)) ? (text ?? null) : null
  return {
    task,
    role: ifMatched(role) ?? ifMatched(navRole),
    state: ifMatched(state),
    project: ifMatched(project),
  }
}
