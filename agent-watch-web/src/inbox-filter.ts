import {
  type InboxItem,
  inboxKindLabel,
  listInboxItems,
  sessionInboxItems,
} from '#inbox-items'
import type { Session } from '#types'

export const INBOX_FILTER_FIELDS = [
  { key: 'project', label: 'Project', prefix: 'project:' },
  { key: 'kind', label: 'Kind', prefix: 'kind:' },
  { key: 'task', label: 'tq task', prefix: 'task:' },
  { key: 'repo', label: 'Repository', prefix: 'repo:' },
  { key: 'engine', label: 'Engine', prefix: 'engine:' },
] as const

export type InboxFilterKey = (typeof INBOX_FILTER_FIELDS)[number]['key']
export type InboxFilter = { key: InboxFilterKey; values: string[] }

export function normalizeInboxFilterValue(key: InboxFilterKey, value: string) {
  const normalized = value.trim().toLowerCase()
  if (key === 'task') return normalized.replace(/^(?:#|tq-)/, '')
  // The Inbox writes To-do for the kind the server calls Todo.
  return key === 'kind' && normalized === 'to-do' ? 'todo' : normalized
}

function splitClauses(query: string) {
  const clauses: string[] = []
  let start = 0
  let quoted = false
  let escaped = false

  for (let index = 0; index < query.length; index += 1) {
    const character = query[index]
    if (escaped) {
      escaped = false
    } else if (character === '\\' && quoted) {
      escaped = true
    } else if (character === '"') {
      quoted = !quoted
    } else if (
      character !== undefined &&
      /\s/.test(character) &&
      !quoted &&
      /\s+(?:project|kind|task|repo|engine):/i.test(query.slice(index))
    ) {
      const whitespace = query.slice(index).match(/^\s+/)?.[0].length ?? 0
      clauses.push(query.slice(start, index).trim())
      start = index + whitespace
      index = start - 1
    }
  }

  clauses.push(query.slice(start).trim())
  return clauses.filter((clause) => clause.length > 0)
}

export function getInboxFilterKeyAt(query: string, cursor: number) {
  let current = ''
  let end = 0
  for (const clause of splitClauses(query)) {
    const start = query.indexOf(clause, end)
    if (start >= cursor) break
    current = clause.toLocaleLowerCase()
    end = start + clause.length
  }
  return INBOX_FILTER_FIELDS.find((field) => current.startsWith(field.prefix))
    ?.key
}

function splitValues(valueList: string) {
  const values: string[] = []
  let value = ''
  let quoted = false
  let escaped = false

  for (const character of valueList) {
    if (escaped) {
      value += character
      escaped = false
    } else if (character === '\\' && quoted) {
      escaped = true
    } else if (character === '"') {
      quoted = !quoted
    } else if (character === ',' && !quoted) {
      values.push(value.trim())
      value = ''
    } else {
      value += character
    }
  }
  values.push(value.trim())
  return values.filter((candidate) => candidate.length > 0)
}

function formatValue(value: string) {
  return /[\s,"]/.test(value)
    ? `"${value.replaceAll('\\', '\\\\').replaceAll('"', '\\"')}"`
    : value
}

// What the filters judge: one item of a session, or a whole session without
// items.
type FilterSubject = { session: Session; kind: string | null }

function subjectValues(
  { session, kind }: FilterSubject,
  key: InboxFilterKey,
): string[] {
  switch (key) {
    case 'project':
      return [session.project]
    case 'kind':
      return kind === null ? [] : [kind]
    case 'task': {
      const linkedTasks = session.tasks ?? []
      const tasks =
        linkedTasks.length > 0
          ? linkedTasks
          : session.task === null
            ? []
            : [session.task]
      return tasks.map((task) => String(task.number))
    }
    case 'repo':
      return [session.repo]
    case 'engine':
      return session.engine === undefined ? [] : [session.engine]
  }
}

export function parseInboxFilterQuery(query: string): InboxFilter[] {
  const conditions = new Map<InboxFilterKey, string[]>()
  const clauses = splitClauses(query.trim())

  for (const clause of clauses) {
    const colonIndex = clause.indexOf(':')
    if (colonIndex < 1) continue
    const prefix = clause.slice(0, colonIndex).toLocaleLowerCase()
    const field = INBOX_FILTER_FIELDS.find(
      (candidate) => candidate.key === prefix,
    )
    if (field === undefined) continue

    const values = splitValues(clause.slice(colonIndex + 1))
    if (values.length === 0) continue

    const currentValues = conditions.get(field.key) ?? []
    for (const value of values) {
      if (
        !currentValues.some(
          (current) =>
            normalizeInboxFilterValue(field.key, current) ===
            normalizeInboxFilterValue(field.key, value),
        )
      ) {
        currentValues.push(value)
      }
    }
    conditions.set(field.key, currentValues)
  }

  return INBOX_FILTER_FIELDS.flatMap(({ key }) => {
    const values = conditions.get(key)
    return values === undefined ? [] : [{ key, values }]
  })
}

export function formatInboxFilterQuery(filters: readonly InboxFilter[]) {
  return INBOX_FILTER_FIELDS.flatMap(({ key }) => {
    const values = filters.find((filter) => filter.key === key)?.values ?? []
    return values.length === 0
      ? []
      : [`${key}:${values.map(formatValue).join(',')}`]
  }).join(' ')
}

function matchesFilters(
  subject: FilterSubject,
  filters: readonly InboxFilter[],
) {
  return filters.every((filter) => {
    const values = subjectValues(subject, filter.key)
    return (
      values.length > 0 &&
      filter.values.some((candidate) =>
        values.some(
          (value) =>
            normalizeInboxFilterValue(filter.key, candidate) ===
            normalizeInboxFilterValue(filter.key, value),
        ),
      )
    )
  })
}

function itemSubject({ session, waiting }: InboxItem): FilterSubject {
  return { session, kind: waiting.kind }
}

export function filterInboxItems(
  items: readonly InboxItem[],
  filters: readonly InboxFilter[],
) {
  return items.filter((item) => matchesFilters(itemSubject(item), filters))
}

// A session with items matches when one of its items does.
export function filterInboxSessions(
  sessions: readonly Session[],
  filters: readonly InboxFilter[],
) {
  if (filters.length === 0) return [...sessions]

  return sessions.filter((session) => {
    // A PR to merge neither keeps nor hides the Later or Done row of its session.
    const items = sessionInboxItems(session).filter(
      ({ waiting }) => waiting.kind !== 'Merge',
    )
    return items.length > 0
      ? filterInboxItems(items, filters).length > 0
      : matchesFilters({ session, kind: session.kind }, filters)
  })
}

export function getInboxFilterOptions(
  sessions: readonly Session[],
  filters: readonly InboxFilter[],
  key: InboxFilterKey,
) {
  const otherFilters = filters.filter((filter) => filter.key !== key)
  // The values come from everything the Inbox lists, the counts from its items.
  const subjects = [
    ...listInboxItems(sessions).map((item) => ({
      ...itemSubject(item),
      count: 1,
    })),
    ...sessions
      .filter(
        (session) =>
          session.isEnded !== true &&
          (session.category === 'later' || session.category === 'done'),
      )
      .map((session) => ({ session, kind: session.kind, count: 0 })),
  ]
  const counts = new Map<string, { value: string; count: number }>()

  for (const subject of subjects) {
    if (!matchesFilters(subject, otherFilters)) continue
    for (const value of subjectValues(subject, key)) {
      const normalized = normalizeInboxFilterValue(key, value)
      // Stopped sessions have nothing to answer, so it is not offered.
      if (key === 'kind' && normalized === 'stopped') continue
      const existing = counts.get(normalized)
      counts.set(normalized, {
        value:
          existing?.value ?? (key === 'kind' ? inboxKindLabel(value) : value),
        count: (existing?.count ?? 0) + subject.count,
      })
    }
  }

  return [...counts.values()].sort((left, right) =>
    left.value.localeCompare(right.value),
  )
}
