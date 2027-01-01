import { expect, it } from 'vitest'

import {
  buildCommandPaletteGroups as buildPaletteResults,
  readRecentSessionIds,
  recordRecentSessionId,
} from '#command-palette-model'
import type { Session } from '#types'

const buildCommandPaletteGroups = (
  ...args: Parameters<typeof buildPaletteResults>
) => buildPaletteResults(...args).groups

function session(
  id: string,
  title: string,
  category: Session['category'],
  task: Session['task'],
  project: string,
): Session {
  return {
    id,
    category,
    isPaused: false,
    kind: 'Question',
    title,
    preview: null,
    elapsedSeconds: 120,
    unread: false,
    task,
    repo: 'example/service',
    branch: `${id}-branch`,
    project,
    parent: null,
    ancestorSessionIds: [],
    pullRequest: null,
  }
}

const task = { id: 'task-a', number: 42, title: 'Improve alerts', priority: 1 }
const sessions = [
  session('session-a', 'Review alert copy', 'needs_action', task, 'alerts'),
  session('session-b', 'Add alert settings', 'in_progress', task, 'alerts'),
  session('session-c', 'Update readme', 'done', null, 'docs'),
]

function memoryStorage(initial: Record<string, string> = {}): Storage {
  const values = new Map(Object.entries(initial))
  return {
    length: values.size,
    clear: () => {
      values.clear()
    },
    getItem: (key: string) => values.get(key) ?? null,
    key: () => null,
    removeItem: (key: string) => {
      values.delete(key)
    },
    setItem: (key: string, value: string) => {
      values.set(key, value)
    },
  }
}

it.each([
  {
    query: 'tq-42',
    expected: [
      { heading: 'SESSIONS', ids: ['session-a', 'session-b'] },
      { heading: 'TQ TASKS', ids: ['task:task-a'] },
    ],
  },
  {
    query: '42',
    expected: [
      { heading: 'SESSIONS', ids: ['session-a', 'session-b'] },
      { heading: 'TQ TASKS', ids: ['task:task-a'] },
    ],
  },
  {
    query: '#42',
    expected: [{ heading: 'TQ TASKS', ids: ['task:task-a'] }],
  },
])('finds a task by number typed as $query', ({ query, expected }) => {
  expect(
    buildCommandPaletteGroups(sessions, query, 'all', []).map((group) => ({
      heading: group.heading,
      ids: group.items.map((item) => item.id),
    })),
  ).toEqual(expected)
})

it.each(['tq', 'tq-', '#tq'])(
  'does not find a task by the number prefix alone: %s',
  (query) => {
    expect(buildCommandPaletteGroups(sessions, query, 'all', [])).toEqual([])
  },
)

const child: Session = {
  ...session('session-child', 'Child work', 'in_progress', null, 'docs'),
  ancestorSessionIds: ['session-c'],
}

const closeAllDone = 'Close all done: Close every done session'

it.each([
  {
    name: 'a session waiting on a to-do',
    list: [
      {
        ...session(
          'todo-session',
          'Review checklist',
          'needs_action',
          null,
          'docs',
        ),
        kind: 'Todo',
      },
    ],
    openSessionId: 'todo-session',
    query: '>close',
    expected: [
      'Close this session: Review checklist · To-do · Asks before closing',
      closeAllDone,
    ],
  },
  {
    name: 'a stopped session',
    list: [
      {
        ...session(
          'stopped-session',
          'Inspect service logs',
          'needs_action',
          null,
          'docs',
        ),
        kind: 'Stopped',
      },
    ],
    openSessionId: 'stopped-session',
    query: '>close',
    expected: [
      'Close this session: Inspect service logs · Stopped · Asks before closing',
      closeAllDone,
    ],
  },
  {
    name: 'a session that needs an answer',
    list: sessions,
    openSessionId: 'session-a',
    query: '>close',
    expected: [
      'Close this session: Review alert copy · Question · Asks before closing',
      closeAllDone,
    ],
  },
  {
    name: 'a Done session with nothing running',
    list: sessions,
    openSessionId: 'session-c',
    query: '>close',
    expected: ['Close this session: Update readme · Done', closeAllDone],
  },
  {
    name: 'a Done session with a living child',
    list: [...sessions, child],
    openSessionId: 'session-c',
    query: '>close',
    expected: [
      'Close this session: Update readme · Done · Asks before closing',
      closeAllDone,
    ],
  },
  {
    name: 'a Done session with a to-do set aside for later',
    list: [
      {
        ...session('session-c', 'Update readme', 'done', null, 'docs'),
        todoLaterCount: 1,
      },
    ],
    openSessionId: 'session-c',
    query: '>close',
    expected: [
      'Close this session: Update readme · Done · Asks before closing',
      closeAllDone,
    ],
  },
  {
    name: 'an ended session',
    list: sessions.map((item) => ({ ...item, isEnded: true })),
    openSessionId: 'session-a',
    query: '>close',
    expected: [closeAllDone],
  },
  {
    name: 'no open conversation',
    list: sessions,
    openSessionId: undefined,
    query: '>close',
    expected: [closeAllDone],
  },
  {
    name: 'every command, after New session',
    list: sessions,
    openSessionId: 'session-c',
    query: '>',
    expected: [
      'New session: Start Claude Code or Codex in a directory',
      'Close this session: Update readme · Done',
      closeAllDone,
      'Restart all sessions now: Restart every live session immediately',
      'Restart all sessions when idle: Restart every live session after it becomes idle',
      'Cancel all scheduled restarts: Cancel every restart scheduled for when idle',
    ],
  },
  {
    name: 'a search for the title of the open session',
    list: sessions,
    openSessionId: 'session-a',
    query: '>Review alert copy',
    expected: [],
  },
])(
  'offers the command to close for $name',
  ({ list, openSessionId, query, expected }) => {
    expect(
      buildCommandPaletteGroups(list, query, 'all', [], openSessionId).flatMap(
        (group) =>
          group.items.map((item) =>
            item.type === 'command'
              ? `${item.label}: ${item.description}`
              : item.id,
          ),
      ),
    ).toEqual(expected)
  },
)

it('keeps the command to close the open session out of the default list', () => {
  expect(
    buildCommandPaletteGroups(sessions, '', 'all', [], 'session-a'),
  ).toEqual(buildCommandPaletteGroups(sessions, '', 'all', []))
})

it('builds default groups from needs-action, recent, and available commands', () => {
  expect(buildCommandPaletteGroups(sessions, '', 'all', ['session-b'])).toEqual(
    [
      {
        heading: 'NEEDS ACTION',
        items: [{ type: 'session', id: 'session-a', session: sessions[0] }],
      },
      {
        heading: 'RECENT',
        items: [{ type: 'session', id: 'session-b', session: sessions[1] }],
      },
      {
        heading: 'COMMANDS',
        items: [
          {
            type: 'command',
            id: 'new-session',
            label: 'New session',
            description: 'Start Claude Code or Codex in a directory',
          },
          {
            type: 'command',
            id: 'close-done',
            label: 'Close all done',
            description: 'Close every done session',
            runsAtOnce: true,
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
            runsAtOnce: true,
          },
        ],
      },
    ],
  )
})

it('shows needs-action and recent sessions without special starred or work-type groups', () => {
  const starred = {
    ...session(
      'starred',
      'Starred session',
      'needs_action',
      null,
      'starred project',
    ),
    isToday: true,
    workType: 'pm',
  }
  const pm = {
    ...session('pm-session', 'PM session', 'needs_action', null, 'platform'),
    workType: 'pm',
  }
  const actionA = session('action-a', 'Action A', 'needs_action', null, 'alpha')
  const actionB = session('action-b', 'Action B', 'needs_action', null, 'beta')
  const actionC = session('action-c', 'Action C', 'needs_action', null, 'gamma')
  const actionD = session('action-d', 'Action D', 'needs_action', null, 'omega')
  const recent = session(
    'recent',
    'Recent session',
    'in_progress',
    null,
    'delta',
  )

  expect(
    buildCommandPaletteGroups(
      [starred, pm, actionA, actionB, actionC, actionD, recent],
      '',
      'all',
      ['pm-session', 'starred', 'action-d', 'recent', 'action-a'],
    ),
  ).toEqual([
    {
      heading: 'NEEDS ACTION',
      items: [
        { type: 'session', id: 'starred', session: starred },
        { type: 'session', id: 'pm-session', session: pm },
        { type: 'session', id: 'action-a', session: actionA },
      ],
    },
    {
      heading: 'RECENT',
      items: [
        { type: 'session', id: 'action-d', session: actionD },
        { type: 'session', id: 'recent', session: recent },
      ],
    },
    {
      heading: 'COMMANDS',
      items: [
        {
          type: 'command',
          id: 'new-session',
          label: 'New session',
          description: 'Start Claude Code or Codex in a directory',
        },
        {
          type: 'command',
          id: 'close-done',
          label: 'Close all done',
          description: 'Close every done session',
          runsAtOnce: true,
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
          runsAtOnce: true,
        },
      ],
    },
  ])
})

it('lists an ended needs-action session under Recent only', () => {
  const endedSession = {
    ...session('ended-session', 'Ended session', 'needs_action', null, 'alpha'),
    isEnded: true,
  }

  expect(
    buildCommandPaletteGroups([endedSession], '', 'all', ['ended-session']).map(
      (group) => ({
        heading: group.heading,
        itemIds: group.items.map((item) => item.id),
      }),
    ),
  ).toEqual([
    { heading: 'RECENT', itemIds: ['ended-session'] },
    {
      heading: 'COMMANDS',
      itemIds: [
        'new-session',
        'close-done',
        'restart-all-now',
        'restart-all-when-idle',
        'cancel-all-restarts',
      ],
    },
  ])
})

it('finds starred and work-type sessions in search results', () => {
  const starred = {
    ...session('starred', 'Starred session', 'needs_action', null, 'alpha'),
    isToday: true,
  }
  const workType = {
    ...session('work-type', 'Review delivery', 'in_progress', null, 'beta'),
    workType: 'project-management',
    workTypeNavLabel: 'PM',
  }

  const results = ['Starred', 'PM'].map((query) =>
    buildCommandPaletteGroups([starred, workType], query, 'all', []),
  )

  expect(results).toEqual([
    [
      {
        heading: 'SESSIONS',
        items: [{ type: 'session', id: 'starred', session: starred }],
      },
    ],
    [
      {
        heading: 'SESSIONS',
        items: [{ type: 'session', id: 'work-type', session: workType }],
      },
    ],
  ])
})

it('matches text and scopes task results from a leading prefix', () => {
  expect(buildCommandPaletteGroups(sessions, '#alert', 'all', [])).toEqual([
    {
      heading: 'TQ TASKS',
      items: [
        {
          type: 'task',
          id: 'task:task-a',
          task,
          sessions: [sessions[0], sessions[1]],
        },
      ],
    },
  ])
})

it('matches projects from an at-sign prefix', () => {
  expect(buildCommandPaletteGroups(sessions, '@alert', 'all', [])).toEqual([
    {
      heading: 'PROJECTS',
      items: [
        {
          type: 'project',
          id: 'project:alerts',
          name: 'alerts',
          sessions: [sessions[0], sessions[1]],
        },
      ],
    },
  ])
})

it('matches sessions by branch name', () => {
  expect(
    buildCommandPaletteGroups(sessions, 'session-b-branch', 'all', []),
  ).toEqual([
    {
      heading: 'SESSIONS',
      items: [{ type: 'session', id: 'session-b', session: sessions[1] }],
    },
  ])
})

it('records a session once at the front of the recent list', () => {
  const storage = memoryStorage()
  recordRecentSessionId(storage, 'session-a')
  recordRecentSessionId(storage, 'session-b')
  recordRecentSessionId(storage, 'session-a')

  expect(readRecentSessionIds(storage)).toEqual(['session-a', 'session-b'])
})

it('falls back to an empty recent list when stored JSON is malformed', () => {
  expect(
    readRecentSessionIds(
      memoryStorage({ agentWatchRecentSessionIds: '{invalid' }),
    ),
  ).toEqual([])
})

it('reports unavailable storage when a recent-session write fails', () => {
  const storage = memoryStorage()
  storage.setItem = () => {
    throw new Error('storage is unavailable')
  }

  expect(recordRecentSessionId(storage, 'session-a')).toEqual(false)
})
