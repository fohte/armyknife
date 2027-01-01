import { describeSession } from '#command-palette-model'
import type { WaitCandidate } from '#components/wait-palette-types'
import {
  parseSearchTerms,
  type SearchDocument,
  searchGroups,
} from '#palette-search'
import type { OpenTqTask } from '#session-task-api'
import type { Session } from '#types'

// tq matches full-width letters and symbols against nothing.
export function toHalfWidth(text: string) {
  return text
    .replace(/[\uff01-\uff5e]/g, (char) =>
      String.fromCharCode(char.charCodeAt(0) - 0xfee0),
    )
    .replaceAll('\u3000', ' ')
}

function uniqueCandidates(candidates: readonly WaitCandidate[]) {
  const seen = new Set<string>()
  return candidates.filter((candidate) => {
    if (seen.has(candidate.id)) return false
    seen.add(candidate.id)
    return true
  })
}

function describeRecord(candidate: WaitCandidate): SearchDocument {
  return {
    title: candidate.title,
    fields: [
      [8, candidate.title],
      [2, candidate.repository],
      [1, candidate.status],
    ],
    numbers: candidate.number === undefined ? [] : [candidate.number],
    githubNumbers: candidate.kind !== 'task',
    tiesKeepOrder: true,
  }
}

export function searchWaitCandidates({
  text,
  taskOnly,
  relatedCandidates,
  searchRecords,
  sessions,
  ownTaskId,
  recentSessionIds,
}: {
  text: string
  taskOnly: boolean
  relatedCandidates: readonly WaitCandidate[]
  // What the server returned for `text`, not for an earlier input.
  searchRecords: readonly WaitCandidate[]
  // Every session that can be waited for, in the order of ⌘K.
  sessions: readonly { session: Session; candidate: WaitCandidate }[]
  ownTaskId: string | null
  recentSessionIds: readonly string[]
}): WaitCandidate[] {
  const records = uniqueCandidates([
    ...relatedCandidates,
    ...searchRecords,
  ]).filter(
    (candidate) =>
      candidate.kind !== 'session' && candidate.reference !== ownTaskId,
  )
  const sessionsById = new Map(
    sessions.map(({ session, candidate }) => [candidate.id, session]),
  )
  const describe = (candidate: WaitCandidate) => {
    const session = sessionsById.get(candidate.id)
    if (session === undefined) return describeRecord(candidate)
    const document = describeSession(session, recentSessionIds)
    return {
      ...document,
      fields: [
        ...document.fields,
        [1, session.engine] as const,
        [1, candidate.status] as const,
      ],
    }
  }
  const [tasks = [], links = [], matchedSessions = []] = searchGroups(
    [
      records.filter((candidate) => candidate.kind === 'task'),
      taskOnly ? [] : records.filter((candidate) => candidate.kind !== 'task'),
      taskOnly
        ? []
        : sessions
            .map(({ candidate }) => candidate)
            .filter((candidate) => candidate.reference !== ownTaskId),
    ],
    parseSearchTerms(text),
    describe,
  )
  const relatedIds = new Set(relatedCandidates.map(({ id }) => id))
  // A matching session stands for its task, unless it is a related one.
  const sessionTaskReferences = new Set(
    matchedSessions.flatMap(({ id, reference }) =>
      reference === undefined || relatedIds.has(id) ? [] : [reference],
    ),
  )
  // tq also matches descriptions and pages, so what it returned stays.
  const serverTasks = searchRecords.filter(
    (candidate) =>
      candidate.kind === 'task' && candidate.reference !== ownTaskId,
  )
  return [
    ...uniqueCandidates([...tasks, ...serverTasks]).map((candidate) =>
      candidate.reference !== undefined &&
      sessionTaskReferences.has(candidate.reference)
        ? { ...candidate, listedAsSession: true }
        : candidate,
    ),
    ...links,
    ...matchedSessions,
  ]
}

// Keeps every task, as the server also matches what is not shown here.
export function rankLinkableTasks(
  tasks: readonly OpenTqTask[],
  query: string,
): OpenTqTask[] {
  const [matched = []] = searchGroups(
    [tasks],
    parseSearchTerms(query),
    (task) => ({
      title: task.title,
      fields: [
        [8, task.title],
        [2, task.project],
      ],
      numbers: [task.number],
      tiesKeepOrder: true,
    }),
  )
  return [...new Set([...matched, ...tasks])]
}
