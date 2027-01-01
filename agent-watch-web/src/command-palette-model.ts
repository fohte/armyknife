import { Result } from 'neverthrow'

import {
  parseSearchTerms,
  type SearchDocument,
  searchGroupsSkippingMissing,
  type SearchHit,
  searchHits,
  type SearchTerm,
  sortGroupsByFirstRow,
} from '#palette-search'
import { closesWithoutAsking } from '#session-child-state'
import { getSessionCloseState } from '#session-close-copy'
import { sessionSearchFields } from '#session-row-match'
import { getSessionTasks } from '#session-task-utils'
import type { Session } from '#types'

export type PaletteScope =
  'all' | 'sessions' | 'tasks' | 'projects' | 'commands'

type PaletteSessionItem = {
  type: 'session'
  id: string
  session: Session
}

type PaletteTaskItem = {
  type: 'task'
  id: string
  task: NonNullable<Session['task']>
  sessions: Session[]
}

type PaletteProjectItem = {
  type: 'project'
  id: string
  name: string
  sessions: Session[]
}

export type PickedPaletteItem = PaletteTaskItem | PaletteProjectItem

type PaletteCommandItem = {
  type: 'command'
  id: string
  label: string
  description: string
  // Set on the command that closes this session.
  closeSessionId?: string
  runsAtOnce?: boolean
}

export type PaletteItem =
  PaletteSessionItem | PaletteTaskItem | PaletteProjectItem | PaletteCommandItem

export type PaletteGroup = {
  heading: string
  items: PaletteItem[]
  // How many rows matched, when not all of them are in `items`.
  total?: number
}

type PaletteResults = {
  groups: PaletteGroup[]
  // The searched terms, without those in `missing`.
  terms: readonly SearchTerm[]
  // The words of the input that no row has, left out of the search.
  missing: readonly string[]
}

const RECENT_SESSION_IDS_KEY = 'agentWatchRecentSessionIds'
const RECENT_SESSION_LIMIT = 8
// Caps the search hits per group, so that a keystroke does not render thousands
// of rows. An empty query is browsing and lists every row.
const SEARCH_RESULT_LIMIT = 50

function safely<T>(action: () => T) {
  return Result.fromThrowable(action, (error: unknown) => error)()
}

export function getRecentSessionStorage(): Storage | null {
  return safely(() => window.localStorage).match(
    (storage) => storage,
    () => null,
  )
}

export function readRecentSessionIds(storage: Storage | null): string[] {
  if (storage === null) return []

  return safely(() => {
    const value = storage.getItem(RECENT_SESSION_IDS_KEY)
    if (value === null) return []

    const parsed: unknown = JSON.parse(value)
    return Array.isArray(parsed)
      ? parsed.filter((entry): entry is string => typeof entry === 'string')
      : []
  }).match(
    (sessionIds) => sessionIds,
    () => [],
  )
}

export function recordRecentSessionId(storage: Storage | null, id: string) {
  if (storage === null) return false
  const recentIds = readRecentSessionIds(storage).filter(
    (recentId) => recentId !== id,
  )
  return safely(() => {
    storage.setItem(
      RECENT_SESSION_IDS_KEY,
      JSON.stringify([id, ...recentIds].slice(0, RECENT_SESSION_LIMIT)),
    )
  }).isOk()
}

// The input without a leading `#`, `@` or `>`, and the scope that prefix picks.
export function splitScopePrefix(input: string) {
  const trimmed = input.trimStart()
  const scopeByPrefix: Record<string, PaletteScope> = {
    '#': 'tasks',
    '@': 'projects',
    '>': 'commands',
  }
  // NFKC folds the full-width `＃`, `＠` and `＞`.
  const scope = scopeByPrefix[trimmed.charAt(0).normalize('NFKC')]
  return {
    scope,
    rest: scope === undefined ? trimmed : trimmed.slice(1).trimStart(),
  }
}

function taskItems(sessions: readonly Session[]): PaletteTaskItem[] {
  const byId = new Map<string, PaletteTaskItem>()
  for (const session of sessions) {
    if (session.task === null) continue
    const item = byId.get(session.task.id)
    if (item === undefined) {
      byId.set(session.task.id, {
        type: 'task',
        id: `task:${session.task.id}`,
        task: session.task,
        sessions: [session],
      })
    } else {
      item.sessions.push(session)
    }
  }
  return Array.from(byId.values()).sort(
    (left, right) => left.task.number - right.task.number,
  )
}

function projectItems(sessions: readonly Session[]): PaletteProjectItem[] {
  const byName = new Map<string, PaletteProjectItem>()
  for (const session of sessions) {
    const name = session.project.trim() || 'Unsorted'
    const item = byName.get(name)
    if (item === undefined) {
      byName.set(name, {
        type: 'project',
        id: `project:${name}`,
        name,
        sessions: [session],
      })
    } else {
      item.sessions.push(session)
    }
  }
  return Array.from(byName.values()).sort((left, right) =>
    left.name.localeCompare(right.name, 'en'),
  )
}

function closeSessionCommands(
  sessions: readonly Session[],
  openSessionId: string | undefined,
): PaletteCommandItem[] {
  const session = sessions.find((candidate) => candidate.id === openSessionId)
  if (session === undefined || session.isEnded === true) return []
  const asks = closesWithoutAsking(session, sessions)
    ? ''
    : ' · Asks before closing'
  return [
    {
      type: 'command',
      id: 'close-session',
      closeSessionId: session.id,
      runsAtOnce: asks === '',
      label: 'Close this session',
      description: `${session.title} · ${getSessionCloseState(session)}${asks}`,
    },
  ]
}

function baseCommands(
  closeSession: readonly PaletteCommandItem[] = [],
): PaletteCommandItem[] {
  return [
    {
      type: 'command',
      id: 'new-session',
      label: 'New session',
      description: 'Start Claude Code or Codex in a directory',
    },
    ...closeSession,
    {
      type: 'command',
      id: 'close-done',
      runsAtOnce: true,
      label: 'Close all done',
      description: 'Close every done session',
    },
    {
      type: 'command',
      id: 'restart-all-now',
      label: 'Restart all sessions now',
      description: 'Restart every live session immediately',
    },
    {
      type: 'command',
      id: 'restart-all-when-idle',
      label: 'Restart all sessions when idle',
      description: 'Restart every live session after it becomes idle',
    },
    {
      type: 'command',
      id: 'cancel-all-restarts',
      runsAtOnce: true,
      label: 'Cancel all scheduled restarts',
      description: 'Cancel every restart scheduled for when idle',
    },
  ]
}

export function describeSession(
  session: Session,
  recentSessionIds: readonly string[],
): SearchDocument {
  const searched = sessionSearchFields(session)
  const tasks = getSessionTasks(session)
  const recentRank = recentSessionIds.indexOf(session.id)
  return {
    title: session.title,
    fields: [
      [8, searched.title],
      [6, searched.role],
      [6, searched.navRole],
      ...tasks.map((task) => [4, task.title] as const),
      [2, searched.branch],
      [2, searched.repo],
      [2, searched.project],
      [1, searched.state],
    ],
    numbers: tasks.map((task) => task.number),
    ended: session.isEnded === true,
    ...(recentRank < 0 ? {} : { recentRank }),
  }
}

function describeItem(
  item: PaletteItem,
  recentSessionIds: readonly string[],
): SearchDocument {
  switch (item.type) {
    case 'session':
      return describeSession(item.session, recentSessionIds)
    case 'task':
      return {
        title: item.task.title,
        fields: [
          [8, item.task.title],
          ...item.sessions.flatMap((session) => [
            [2, session.repo] as const,
            [2, session.project] as const,
          ]),
        ],
        numbers: [item.task.number],
      }
    case 'project':
      return {
        title: item.name,
        fields: [
          [8, item.name],
          ...item.sessions.map((session) => [2, session.repo] as const),
        ],
        numbers: [],
      }
    case 'command':
      return {
        title: item.label,
        fields: [
          [8, item.label],
          // The description holds a session title, which a session search would hit.
          [4, item.closeSessionId === undefined ? item.description : null],
        ],
        numbers: [],
        // Enter runs the first command at once, some without asking, so a tie
        // must not move one above the command listed before it.
        tiesKeepOrder: true,
        runsAtOnce: item.runsAtOnce === true,
      }
  }
}

function searchPaletteGroups(
  groups: readonly PaletteGroup[],
  input: string,
  recentSessionIds: readonly string[],
): PaletteResults {
  const describe = (item: PaletteItem) => describeItem(item, recentSessionIds)
  const search = searchGroupsSkippingMissing(
    groups.map((group) => group.items),
    parseSearchTerms(input),
    describe,
  )
  const { terms, missing } = search
  const found = groups.flatMap(({ heading }, index): PaletteGroup[] => {
    const hits = search.groups[index] ?? []
    if (hits.length === 0) return []
    return terms.length === 0 || hits.length <= SEARCH_RESULT_LIMIT
      ? [{ heading, items: [...hits] }]
      : [
          {
            heading,
            items: hits.slice(0, SEARCH_RESULT_LIMIT),
            total: hits.length,
          },
        ]
  })
  return {
    groups: sortGroupsByFirstRow(found, terms, describe),
    terms,
    missing,
  }
}

export function buildCommandPaletteGroups(
  sessions: readonly Session[],
  input: string,
  selectedScope: PaletteScope,
  recentSessionIds: readonly string[],
  openSessionId?: string,
): PaletteResults {
  const prefixed = splitScopePrefix(input)
  const scope = prefixed.scope ?? selectedScope

  if (scope === 'all' && parseSearchTerms(prefixed.rest).length === 0) {
    const sessionItem = (session: Session): PaletteSessionItem => ({
      type: 'session',
      id: session.id,
      session,
    })
    const sessionsById = new Map(
      sessions.map((session) => [session.id, session] as const),
    )
    const needsAction = sessions
      .filter(
        (session) =>
          session.category === 'needs_action' && session.isEnded !== true,
      )
      .slice(0, 3)
      .map(sessionItem)
    const displayedSessionIds = new Set(
      needsAction.map((session) => session.id),
    )
    const recentSessions = recentSessionIds.flatMap((id) => {
      const session = sessionsById.get(id)
      return session === undefined || displayedSessionIds.has(id)
        ? []
        : [sessionItem(session)]
    })
    const groups = [
      {
        heading: 'NEEDS ACTION',
        items: needsAction,
      },
      { heading: 'RECENT', items: recentSessions },
      { heading: 'COMMANDS', items: baseCommands() },
    ]
    return {
      groups: groups.filter((group) => group.items.length > 0),
      terms: [],
      missing: [],
    }
  }

  // Groups whose first rows tie are listed in this order.
  const candidates: Array<PaletteGroup & { scope: PaletteScope }> = [
    {
      scope: 'sessions',
      heading: 'SESSIONS',
      items: sessions.map((session) => ({
        type: 'session',
        id: session.id,
        session,
      })),
    },
    {
      scope: 'commands',
      heading: 'COMMANDS',
      items: baseCommands(closeSessionCommands(sessions, openSessionId)),
    },
    { scope: 'tasks', heading: 'TQ TASKS', items: taskItems(sessions) },
    { scope: 'projects', heading: 'PROJECTS', items: projectItems(sessions) },
  ]
  return searchPaletteGroups(
    candidates.filter((group) => scope === 'all' || scope === group.scope),
    prefixed.rest,
    recentSessionIds,
  )
}

// The list inside a picked task or project: `#`, `@` and `>` do not pick a scope
// here, unlike in `buildCommandPaletteGroups`. It holds the sessions the row had
// when it was picked, so later ones are not added.
export function buildPickedSessionGroups(
  sessions: readonly Session[],
  picked: PickedPaletteItem,
  input: string,
  recentSessionIds: readonly string[],
): PaletteResults {
  const pickedIds = new Set(picked.sessions.map((session) => session.id))
  const items = sessions
    .filter((session) => pickedIds.has(session.id))
    .map((session) => ({ type: 'session' as const, id: session.id, session }))
  return searchPaletteGroups(
    [{ heading: 'SESSIONS', items }],
    input,
    recentSessionIds,
  )
}

// What each row matched.
export function paletteSearchHits({
  groups,
  terms,
}: PaletteResults): ReadonlyMap<string, readonly SearchHit[]> {
  if (terms.length === 0) return new Map()
  return new Map(
    groups.flatMap((group) =>
      group.items.map(
        (item) => [item.id, searchHits(terms, describeItem(item, []))] as const,
      ),
    ),
  )
}
