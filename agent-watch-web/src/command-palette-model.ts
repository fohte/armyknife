import { Result } from 'neverthrow'

import { closesWithoutAsking } from '#session-child-state'
import { getSessionCloseState } from '#session-close-copy'
import { searchableTaskNumber } from '#task-reference'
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
}

export type PaletteItem =
  PaletteSessionItem | PaletteTaskItem | PaletteProjectItem | PaletteCommandItem

export type PaletteGroup = {
  heading: string
  items: PaletteItem[]
}

const RECENT_SESSION_IDS_KEY = 'agentWatchRecentSessionIds'
const RECENT_SESSION_LIMIT = 8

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

function resolveScope(query: string, selectedScope: PaletteScope) {
  const prefix = query.trimStart()[0]
  const scopeByPrefix: Record<string, PaletteScope> = {
    '#': 'tasks',
    '@': 'projects',
    '>': 'commands',
  }
  const prefixScope = prefix === undefined ? undefined : scopeByPrefix[prefix]
  return {
    scope: prefixScope ?? selectedScope,
    query:
      prefixScope === undefined ? query.trim() : query.trim().slice(1).trim(),
  }
}

function matches(query: string, ...values: Array<string | null | undefined>) {
  const needle = query.toLocaleLowerCase()
  return (
    needle.length === 0 ||
    values.some(
      (value) =>
        value !== null &&
        value !== undefined &&
        value.toLocaleLowerCase().includes(needle),
    )
  )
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
      label: 'Cancel all scheduled restarts',
      description: 'Cancel every restart scheduled for when idle',
    },
  ]
}

function itemMatches(query: string, item: PaletteItem) {
  switch (item.type) {
    case 'session':
      return matches(
        query,
        item.session.title,
        item.session.kind,
        item.session.workType,
        item.session.workTypeNavLabel,
        item.session.task?.title,
        item.session.task === null
          ? null
          : searchableTaskNumber(query, item.session.task.number),
        item.session.branch,
        item.session.project,
        item.session.repo,
      )
    case 'task':
      return matches(
        query,
        item.task.title,
        searchableTaskNumber(query, item.task.number),
        ...item.sessions.map((session) => session.repo),
        ...item.sessions.map((session) => session.project),
      )
    case 'project':
      return matches(
        query,
        item.name,
        ...item.sessions.map((session) => session.repo),
      )
    case 'command':
      // The description holds a session title, which a session search would hit.
      return matches(
        query,
        item.label,
        item.closeSessionId === undefined ? item.description : null,
      )
  }
}

export function buildCommandPaletteGroups(
  sessions: readonly Session[],
  input: string,
  selectedScope: PaletteScope,
  recentSessionIds: readonly string[],
  openSessionId?: string,
): PaletteGroup[] {
  const { scope, query } = resolveScope(input, selectedScope)
  const tasks = taskItems(sessions)
  const projects = projectItems(sessions)

  if (query.length === 0 && scope === 'all') {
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
    return groups.filter((group) => group.items.length > 0)
  }

  const sessionItems = sessions
    .filter((session) =>
      itemMatches(query, { type: 'session', id: session.id, session }),
    )
    .map((session) => ({ type: 'session' as const, id: session.id, session }))
  const commands = baseCommands(closeSessionCommands(sessions, openSessionId))
  const candidates: Array<[PaletteScope, string, PaletteItem[]]> = [
    ['sessions', 'SESSIONS', sessionItems],
    ['tasks', 'TQ TASKS', tasks],
    ['projects', 'PROJECTS', projects],
    ['commands', 'COMMANDS', commands],
  ]
  return candidates.flatMap(([candidateScope, heading, items]) => {
    if (scope !== 'all' && scope !== candidateScope) return []
    const filtered = items.filter((item) => itemMatches(query, item))
    return filtered.length === 0 ? [] : [{ heading, items: filtered }]
  })
}

// The list inside a picked task or project: `#`, `@` and `>` are plain text
// here, unlike in `buildCommandPaletteGroups`. It holds the sessions the row had
// when it was picked, so later ones are not added.
export function buildPickedSessionGroups(
  sessions: readonly Session[],
  picked: PickedPaletteItem,
  input: string,
): PaletteGroup[] {
  const pickedIds = new Set(picked.sessions.map((session) => session.id))
  const items = sessions
    .filter((session) => pickedIds.has(session.id))
    .map((session) => ({ type: 'session' as const, id: session.id, session }))
    .filter((item) => itemMatches(input.trim(), item))
  return items.length === 0 ? [] : [{ heading: 'SESSIONS', items }]
}
