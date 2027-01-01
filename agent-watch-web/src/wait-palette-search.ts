import { describeSession } from '#command-palette-model'
import type { WaitCandidate } from '#components/wait-palette-types'
import {
  parseSearchTerms,
  type SearchDocument,
  searchGroups,
  searchHits,
} from '#palette-search'
import type { OpenTqTask } from '#session-task-api'
import type { Session } from '#types'

// What to send to tq, which matches a task number only as `12` or `#12`, and
// does not match full-width input against half-width text.
export function serverQuery(text: string) {
  const [term, ...rest] = parseSearchTerms(text)
  if (rest.length === 0 && typeof term?.number === 'string') return term.number
  return text
    .replace(/[\uff01-\uff5e]/g, (char) =>
      String.fromCharCode(char.charCodeAt(0) - 0xfee0),
    )
    .replaceAll('\u3000', ' ')
}

// For a task tq returned: every word is somewhere in it, maybe in text not shown
// here. The input itself makes that an exact match, which keeps the task and
// forgives no typo beside it, weighted to rank below any match on screen.
function tqMatch(query: string) {
  return [0.1, query] as const
}

function uniqueCandidates(candidates: readonly WaitCandidate[]) {
  const seen = new Set<string>()
  return candidates.filter((candidate) => {
    if (seen.has(candidate.id)) return false
    seen.add(candidate.id)
    return true
  })
}

function describeRecord(
  candidate: WaitCandidate,
  // Null unless tq returned it.
  tqQuery: string | null,
): SearchDocument {
  return {
    title: candidate.title,
    fields: [
      [8, candidate.title],
      [2, candidate.repository],
      [1, candidate.status],
      ...(tqQuery === null ? [] : [tqMatch(tqQuery)]),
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
  const tqIds = new Set(searchRecords.map(({ id }) => id))
  const describe = (candidate: WaitCandidate) => {
    const session = sessionsById.get(candidate.id)
    if (session === undefined) {
      return describeRecord(candidate, tqIds.has(candidate.id) ? text : null)
    }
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
  const terms = parseSearchTerms(text)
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
    terms,
    describe,
  )
  const relatedIds = new Set(relatedCandidates.map(({ id }) => id))
  // A matching session stands for its task, unless it is a related one.
  const sessionTaskReferences = new Set(
    matchedSessions.flatMap(({ id, reference }) =>
      reference === undefined || relatedIds.has(id) ? [] : [reference],
    ),
  )
  const found = [
    ...tasks.map((candidate) =>
      candidate.reference !== undefined &&
      sessionTaskReferences.has(candidate.reference) &&
      // A search by its number asks for the task itself.
      !terms.some(({ number }) => number === String(candidate.number))
        ? { ...candidate, listedAsSession: true }
        : candidate,
    ),
    ...links,
    ...matchedSessions,
  ]
  return terms.length === 0
    ? found
    : found.map((candidate) => ({
        ...candidate,
        hits: searchHits(terms, describe(candidate)),
      }))
}

export function describeLinkableTask(
  task: OpenTqTask,
  // The input that tq returned `task` for.
  query: string,
): SearchDocument {
  return {
    title: task.title,
    fields: [[8, task.title], [2, task.project], tqMatch(query)],
    numbers: [task.number],
    tiesKeepOrder: true,
  }
}

// `tasks` are those tq returned for `query`, so none is dropped.
export function rankLinkableTasks(
  tasks: readonly OpenTqTask[],
  query: string,
): readonly OpenTqTask[] {
  const [ranked = []] = searchGroups([tasks], parseSearchTerms(query), (task) =>
    describeLinkableTask(task, query),
  )
  return ranked
}
