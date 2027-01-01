import type { PaletteItem } from '#command-palette-model'
import { matchRanges, type SearchHit } from '#palette-search'
import {
  joinMarked,
  mark,
  type Marked,
  markNumber,
  plain,
} from '#search-highlight'
import { sessionKindTone } from '#session-kind-label'
import { matchesTask } from '#session-row-match'
import type { Session } from '#types'

export function itemResultTitle(item: PaletteItem) {
  switch (item.type) {
    case 'session':
      return item.session.title
    case 'task':
      return `tq-${String(item.task.number)} ${item.task.title}`
    case 'project':
      return item.name
    case 'command':
      return item.label
  }
}

// The two lines of a row that is not a session.
export function itemMarkedText(
  item: Exclude<PaletteItem, { type: 'session' }>,
  hits: readonly SearchHit[],
): { title: Marked; subtitle: Marked } {
  switch (item.type) {
    case 'task':
      return {
        title: joinMarked([
          plain('tq-'),
          markNumber(hits, item.task.number),
          plain(' '),
          mark(hits, item.task.title),
        ]),
        subtitle: taskSubtitle(item, hits),
      }
    case 'project':
      return {
        title: mark(hits, item.name),
        subtitle: aggregateSubtitle(item.sessions, hits),
      }
    case 'command':
      return {
        title: mark(hits, item.label),
        // The description of this command holds a session title, so it is not
        // searched and nothing in it is highlighted.
        subtitle:
          item.closeSessionId === undefined
            ? mark(hits, item.description)
            : plain(item.description),
      }
  }
}

function projects(sessions: readonly Session[]) {
  return Array.from(new Set(sessions.map((session) => session.project)))
}

function repositories(sessions: readonly Session[]) {
  return Array.from(new Set(sessions.map((session) => session.repo)))
}

function taskSubtitle(
  item: Extract<PaletteItem, { type: 'task' }>,
  hits: readonly SearchHit[],
) {
  const count = item.sessions.length
  const sessionLabel = count === 1 ? 'session' : 'sessions'
  const summary = plain(
    `P${String(item.task.priority ?? '—')} · ${String(count)} ${sessionLabel}`,
  )
  // A repository or a project is named only for the words that the title does
  // not show.
  const unshown = hits.filter((hit) => !matchesTask(hit, item.task))
  const matched = [
    repositories(item.sessions),
    projects(item.sessions),
  ].flatMap((names) => {
    const found = names.filter((name) =>
      unshown.some((hit) => matchRanges(hit, name).length > 0),
    )
    return found.length === 0
      ? []
      : [
          joinMarked(
            found.map((name) => mark(hits, name)),
            ', ',
          ),
        ]
  })
  return joinMarked([summary, ...matched], ' · ')
}

function aggregateSubtitle(
  sessions: readonly Session[],
  hits: readonly SearchHit[],
) {
  const needsActionCount = sessions.filter(
    (session) => session.category === 'needs_action',
  ).length
  return joinMarked(
    [
      plain(
        `${String(sessions.length)} sessions · ${String(needsActionCount)} need action`,
      ),
      joinMarked(
        repositories(sessions).map((repo) => mark(hits, repo)),
        ', ',
      ),
    ],
    ' · ',
  )
}

export function itemColor(item: PaletteItem) {
  if (item.type === 'session') return sessionKindTone(item.session)
  if (item.type === 'command') return 'command'
  return item.type
}

export function itemIcon(item: PaletteItem) {
  if (item.type === 'task') return '#'
  if (item.type === 'project') return '▤'
  if (item.type === 'command') {
    return item.id === 'new-session' ? '+' : '›'
  }
  if (item.session.kind === 'Error') return '×'

  switch (item.session.category) {
    case 'needs_action':
      return '◆'
    case 'later':
      return '◷'
    case 'waiting':
      return '⌛︎'
    case 'in_progress':
      return '●'
    case 'done':
      return '✓'
    default:
      return '•'
  }
}
