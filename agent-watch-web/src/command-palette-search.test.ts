import { expect, it } from 'vitest'

import {
  buildCommandPaletteGroups as buildPaletteResults,
  buildPickedSessionGroups as buildPickedResults,
  type PaletteGroup,
  paletteSearchHits,
} from '#command-palette-model'
import type { Session, SessionTask } from '#types'

const buildCommandPaletteGroups = (
  ...args: Parameters<typeof buildPaletteResults>
) => buildPaletteResults(...args).groups

const buildPickedSessionGroups = (
  ...args: Parameters<typeof buildPickedResults>
) => buildPickedResults(...args).groups

function session(
  id: string,
  title: string,
  overrides: Partial<Session> = {},
): Session {
  return {
    id,
    category: 'in_progress',
    isPaused: false,
    kind: null,
    title,
    preview: null,
    elapsedSeconds: 120,
    unread: false,
    task: null,
    repo: 'example/pantry',
    project: 'home',
    parent: null,
    ancestorSessionIds: [],
    pullRequest: null,
    ...overrides,
  }
}

function task(id: string, number: number, title: string): SessionTask {
  return { id, number, title, priority: 1 }
}

const kitchen = { repo: 'example/kitchen', project: 'kitchen' }
const garden = { repo: 'example/garden', project: 'garden' }

const sessions = [
  session('ended-pm', 'kitchen PM', { ...kitchen, isEnded: true }),
  session('kitchen-pm', 'kitchen PM', kitchen),
  session('garden-pm', 'garden PM', garden),
  session('timer', 'Calibrate the oven timer', {
    ...kitchen,
    branch: 'oven_timer-v2',
    task: task('905', 905, 'オーブンの時間がずれる'),
  }),
  session('recipe', 'レシピの並べ替えを実装'),
  session('inventory', 'Equipment inventory'),
  session('seedlings', 'Water the seedlings'),
]

function ids(groups: readonly PaletteGroup[]) {
  return Object.fromEntries(
    groups.map((group) => [group.heading, group.items.map((item) => item.id)]),
  )
}

function search(
  query: string,
  list: readonly Session[] = sessions,
  recentSessionIds: readonly string[] = [],
) {
  return ids(buildCommandPaletteGroups(list, query, 'all', recentSessionIds))
}

const kitchenPm = { SESSIONS: ['kitchen-pm', 'ended-pm'] }
const timer = { SESSIONS: ['timer'] }
const timerAndTask = { SESSIONS: ['timer'], 'TQ TASKS': ['task:905'] }
const recipe = { SESSIONS: ['recipe'] }

it.each([
  { query: 'pm kitchen', expected: kitchenPm },
  { query: 'kitchen pm', expected: kitchenPm },
  { query: 'ＰＭ　ＫＩＴＣＨＥＮ', expected: kitchenPm },
  // The same score, so the title covered more by the query comes first.
  {
    query: 'pm',
    expected: { SESSIONS: ['garden-pm', 'kitchen-pm', 'ended-pm'] },
  },
])(
  'puts a live session before an ended one opened more recently: $query',
  ({ query, expected }) => {
    expect(search(query, sessions, ['ended-pm'])).toEqual(expected)
  },
)

it.each([
  { query: 'kitchen 905', expected: timerAndTask },
  { query: 'timer oven', expected: timer },
  { query: 'オーブン kitchen', expected: timerAndTask },
  { query: 'ﾚｼﾋﾟ', expected: recipe },
  { query: '並べ替え レシピ', expected: recipe },
  { query: 'おーぶん', expected: timerAndTask },
  { query: 'おーぶn', expected: timerAndTask },
  { query: 'オーブn', expected: timerAndTask },
  { query: 'oven-timer', expected: timer },
  { query: 'oventimer', expected: timer },
  { query: 'OVEN/timer.v2', expected: timer },
  { query: 'oventimerv2', expected: timer },
  { query: 'seedlngs', expected: { SESSIONS: ['seedlings'] } },
  { query: 'kichen pm', expected: kitchenPm },
  { query: 'kitchan pm', expected: kitchenPm },
  { query: 'kitcchen pm', expected: kitchenPm },
  // Capitals and vowels after kana are words, not unconverted romaji.
  { query: 'レシピUI', expected: {} },
  {
    query: 'ktichen',
    expected: {
      SESSIONS: ['kitchen-pm', 'ended-pm', 'timer'],
      'TQ TASKS': ['task:905'],
      PROJECTS: ['project:kitchen'],
    },
  },
  { query: 'pm oven', expected: {} },
  { query: 'garden kitchen', expected: {} },
  // A typo needs the first letter right and four letters or more.
  { query: 'xven', expected: {} },
  { query: 'ovn', expected: {} },
])('finds by every word typed as $query', ({ query, expected }) => {
  expect(search(query)).toEqual(expected)
})

it('does not forgive a typo in a number', () => {
  const list = [session('port', 'Open port 8080')]

  expect(search('8081', list)).toEqual({})
})

const sessionCommands = [
  'new-session',
  'close-session',
  'restart-all-now',
  'restart-all-when-idle',
  'close-done',
]

it.each([
  { query: '>session', expected: sessionCommands },
  { query: '>ses', expected: sessionCommands },
  { query: '>close', expected: ['close-session', 'close-done'] },
])(
  'keeps tied commands in their listed order: $query',
  ({ query, expected }) => {
    expect(
      ids(buildCommandPaletteGroups(sessions, query, 'all', [], 'kitchen-pm')),
    ).toEqual({ COMMANDS: expected })
  },
)

it.each([
  { query: '905', expected: timerAndTask },
  { query: 'tq-905', expected: timerAndTask },
  { query: 'tq 905', expected: timerAndTask },
  { query: 'ｔｑ－９０５', expected: timerAndTask },
  { query: 'tqー905', expected: timerAndTask },
  { query: '#905', expected: { 'TQ TASKS': ['task:905'] } },
  { query: '＃905', expected: { 'TQ TASKS': ['task:905'] } },
  { query: '＠kitchen', expected: { PROJECTS: ['project:kitchen'] } },
  {
    query: '＞close done',
    expected: { COMMANDS: ['close-done'] },
  },
])('finds a number or a scope typed as $query', ({ query, expected }) => {
  expect(search(query)).toEqual(expected)
})

it('treats a query of separators only as an empty one', () => {
  expect(search(' - _ ')).toEqual(search(''))
})

it('ranks a whole number above the start of one', () => {
  const list = [
    session('longer', 'Prune roses', { task: task('a', 9051, 'Roses') }),
    session('whole', 'Rake leaves', { task: task('b', 905, 'Leaves') }),
  ]

  expect(search('905', list)).toEqual({
    SESSIONS: ['whole', 'longer'],
    'TQ TASKS': ['task:b', 'task:a'],
  })
})

it('finds a session by a linked task other than its primary one', () => {
  const primary = task('a', 11, 'Sharpen knives')
  const list = [
    session('linked', 'Tidy up', {
      task: primary,
      tasks: [primary, task('b', 22, 'Descale kettle')],
    }),
  ]

  const found = ['descale', 'tq-22'].map((query) => search(query, list))

  expect(found).toEqual([{ SESSIONS: ['linked'] }, { SESSIONS: ['linked'] }])
})

it.each([
  {
    query: '12',
    expected: {
      SESSIONS: ['kettle', 'node'],
      'TQ TASKS': ['task:b', 'task:a'],
    },
  },
  { query: '#12', expected: { 'TQ TASKS': ['task:b', 'task:a'] } },
])(
  'ranks a whole number above a title that contains it: $query',
  ({ query, expected }) => {
    const list = [
      session('node', 'Upgrade to Node 12', {
        task: task('a', 40, 'Revert #12'),
      }),
      session('kettle', 'Rake leaves', {
        task: task('b', 12, 'Tune the kettle'),
      }),
    ]

    expect(search(query, list)).toEqual(expected)
  },
)

it('ranks by the field and the strength of the match', () => {
  const list = [
    session('inside', 'Repaint'),
    session('branch', 'Tidy up', { branch: 'paint' }),
    session('start', 'Painting'),
    session('whole', 'Paint the fence'),
  ]

  expect(search('paint', list)).toEqual({
    SESSIONS: ['whole', 'start', 'inside', 'branch'],
  })
})

it('orders ties by how recently they were opened', () => {
  const list = [
    session('first', 'Mop floor'),
    session('second', 'Mop floor'),
    session('third', 'Mop floor'),
  ]

  expect(search('mop', list, ['third', 'second'])).toEqual({
    SESSIONS: ['third', 'second', 'first'],
  })
})

it('ranks a title made up of the words above a more recent longer one', () => {
  const list = [
    session('longer', 'Mop floor today'),
    session('whole', 'Mop floor'),
  ]

  expect(search('floor mop', list, ['longer'])).toEqual({
    SESSIONS: ['whole', 'longer'],
  })
})

it('ranks a title with the words in the typed order first', () => {
  const list = [
    session('reversed', 'floor mop today'),
    session('typed', 'mop floor today'),
  ]

  expect(search('mop floor', list)).toEqual({
    SESSIONS: ['typed', 'reversed'],
  })
})

it('forgives a typo only when nothing matches exactly', () => {
  const list = [
    session('times', 'Print the times sheet'),
    session('timer', 'Reset the timer'),
  ]

  expect(search('timer', list)).toEqual({ SESSIONS: ['timer'] })
})

function ordered(
  query: string,
  list: readonly Session[],
  openSessionId?: string,
) {
  return buildCommandPaletteGroups(list, query, 'all', [], openSessionId).map(
    (group) => [group.heading, group.items.map((item) => item.id)],
  )
}

const restartCommands = [
  'restart-all-now',
  'restart-all-when-idle',
  'cancel-all-restarts',
]

it.each(['restart all', 'ＲＥＳＴＡＲＴ　ＡＬＬ'])(
  'lists the kinds by their first rows, then by a title starting with %s',
  (query) => {
    const list = [
      session('dialog', '全体の Restart all を見直す', {
        branch: 'restart-all-dialog',
        task: task('2064', 2064, 'Restart all を待つあいだの表示'),
      }),
      session('workers', '送信ワーカーを入れ直す', {
        branch: 'restart-all-workers',
        task: task('2058', 2058, 'ワーカーの入れ替え'),
      }),
    ]

    expect(ordered(query, list)).toEqual([
      ['COMMANDS', restartCommands],
      ['TQ TASKS', ['task:2064']],
      ['SESSIONS', ['dialog', 'workers']],
    ])
  },
)

it('keeps a session above a command when both titles start with the input', () => {
  const list = [session('kiosk', 'Restart the kiosk')]

  expect(ordered('restart', list)).toEqual([
    ['SESSIONS', ['kiosk']],
    ['COMMANDS', restartCommands],
  ])
})

it.each([
  {
    name: 'Close all done',
    query: 'close',
    openSessionId: undefined,
    commands: ['close-done'],
  },
  {
    name: 'Close this session',
    query: 'close',
    openSessionId: 'finished',
    commands: ['close-session', 'close-done'],
  },
  {
    name: 'Cancel all scheduled restarts',
    query: 'cancel',
    openSessionId: undefined,
    commands: ['cancel-all-restarts'],
  },
])(
  'keeps a tied session above $name, which runs without asking',
  ({ query, openSessionId, commands }) => {
    const list = [
      session('screen', `ダイアログの ${query} を直す`),
      session('finished', 'Tidy up', { category: 'done' }),
    ]

    expect(ordered(query, list, openSessionId)).toEqual([
      ['SESSIONS', ['screen']],
      ['COMMANDS', commands],
    ])
  },
)

it('does not move down a Close this session that asks first', () => {
  const list = [
    session('screen', 'ダイアログの close を直す'),
    session('running', 'Tidy up'),
  ]

  expect(ordered('close', list, 'running')).toEqual([
    ['COMMANDS', ['close-session', 'close-done']],
    ['SESSIONS', ['screen']],
  ])
})

it('lists tq tasks above projects when their first rows tie', () => {
  const list = [
    session('stock', 'Tidy up', {
      repo: 'example/shelf',
      project: 'pantry',
      task: task('a', 11, 'Pantry'),
    }),
  ]

  expect(ordered('pantry', list)).toEqual([
    ['TQ TASKS', ['task:a']],
    ['PROJECTS', ['project:pantry']],
    ['SESSIONS', ['stock']],
  ])
})

it('lists a tied tq task above a command that runs without asking', () => {
  const list = [
    session('linked', 'Tidy up', {
      task: task('a', 11, '画面の close を直す'),
    }),
  ]

  expect(ordered('close', list)).toEqual([
    ['TQ TASKS', ['task:a']],
    ['COMMANDS', ['close-done']],
    ['SESSIONS', ['linked']],
  ])
})

it('lists a tq task matched by title above a session matched by branch', () => {
  const list = [
    session('branch', 'Tidy up', { branch: 'descale' }),
    session('linked', 'Clean the counter', {
      task: task('a', 11, 'Descale kettle'),
    }),
  ]

  expect(ordered('descale', list)).toEqual([
    ['TQ TASKS', ['task:a']],
    ['SESSIONS', ['linked', 'branch']],
  ])
})

it('lists a stronger match above a title that starts with the input', () => {
  const list = [
    session('manual', 'Descaler manual'),
    session('linked', 'Clean the counter', {
      task: task('a', 11, 'Order descale tablets'),
    }),
  ]

  expect(ordered('descale', list)).toEqual([
    ['TQ TASKS', ['task:a']],
    ['SESSIONS', ['manual', 'linked']],
  ])
})

it('orders the kinds and highlights the rows by the words left', () => {
  const list = [
    session('manual', 'Descaler manual'),
    session('linked', 'Clean the counter', {
      task: task('a', 11, 'Order descale tablets'),
    }),
  ]
  const results = buildPaletteResults(list, 'descale giraffe', 'all', [])
  const hits = paletteSearchHits(results)

  expect(
    results.groups.map((group) => [
      group.heading,
      group.items.map((item) => [
        item.id,
        hits.get(item.id)?.map((hit) => hit.term.raw),
      ]),
    ]),
  ).toEqual([
    ['TQ TASKS', [['task:a', ['descale']]]],
    [
      'SESSIONS',
      [
        ['manual', ['descale']],
        ['linked', ['descale']],
      ],
    ],
  ])
})

it.each([
  { query: 'mop', matched: 51, listed: 50, total: 51 },
  { query: 'mop giraffe', matched: 51, listed: 50, total: 51 },
  { query: 'mop', matched: 50, listed: 50, total: undefined },
  { query: '', matched: 60, listed: 60, total: undefined },
])(
  'lists $listed of $matched rows for the query "$query"',
  ({ query, matched, listed, total }) => {
    const many = Array.from({ length: matched }, (_, index) =>
      session(`mop-${String(index)}`, 'Mop floor'),
    )

    expect(
      buildCommandPaletteGroups(many, query, 'sessions', []).map((group) => ({
        listed: group.items.length,
        total: group.total,
      })),
    ).toEqual([{ listed, total }])
  },
)

function summary({ groups, missing }: ReturnType<typeof buildPaletteResults>) {
  return { missing, groups: ids(groups) }
}

const nothing = { missing: [], groups: {} }

it.each([
  {
    name: 'one word',
    query: 'giraffe pm kitchen',
    expected: { missing: ['giraffe'], groups: kitchenPm },
  },
  {
    name: 'two words, once each, in the typed order and case',
    query: 'Giraffe pm ａｃｃｏｒｄｉｏｎ kitchen giraffe',
    expected: { missing: ['giraffe', 'accordion'], groups: kitchenPm },
  },
  {
    name: 'a task number written with a space',
    query: 'TQ 12 pm kitchen',
    expected: { missing: ['TQ-12'], groups: kitchenPm },
  },
  { name: 'every word', query: 'giraffe accordion', expected: nothing },
  {
    name: 'words that only different rows have',
    query: 'inventory seedlings',
    expected: nothing,
  },
  {
    name: 'words left that only different rows have',
    query: 'inventory seedlings giraffe',
    expected: nothing,
  },
  {
    name: 'a word beside one that a typo finds',
    query: 'inventroy giraffe',
    expected: { missing: ['giraffe'], groups: { SESSIONS: ['inventory'] } },
  },
  {
    name: 'a word that only another kind has',
    query: '#inventory オーブン',
    expected: { missing: ['inventory'], groups: { 'TQ TASKS': ['task:905'] } },
  },
  {
    name: 'a word beside one of commands that run at once',
    query: '>all giraffe',
    expected: {
      missing: ['giraffe'],
      groups: { COMMANDS: ['restart-all-now', 'restart-all-when-idle'] },
    },
  },
  {
    name: 'a word beside one of only a command that runs at once',
    query: '>done giraffe',
    expected: nothing,
  },
])('leaves out of the search $name', ({ query, expected }) => {
  expect(summary(buildPaletteResults(sessions, query, 'all', []))).toEqual(
    expected,
  )
})

it.each([
  { query: 'giraffe oven', missing: ['giraffe'] },
  // Only a session outside the picked project has it.
  { query: 'garden oven', missing: ['garden'] },
])(
  'leaves a word that no session of a picked project has out of "$query"',
  ({ query, missing }) => {
    const picked = {
      type: 'project' as const,
      id: 'project:kitchen',
      name: 'kitchen',
      sessions: sessions.filter((item) => item.project === 'kitchen'),
    }

    expect(
      summary(buildPickedResults(sessions, picked, query, ['ended-pm'])),
    ).toEqual({ missing, groups: timer })
  },
)

it.each([
  { query: 'pm kitchen', expected: kitchenPm },
  { query: 'tq-905', expected: timer },
  { query: '', expected: { SESSIONS: ['ended-pm', 'kitchen-pm', 'timer'] } },
])(
  'searches the sessions of a picked project by the same rules: "$query"',
  ({ query, expected }) => {
    const picked = {
      type: 'project' as const,
      id: 'project:kitchen',
      name: 'kitchen',
      sessions: sessions.filter((item) => item.project === 'kitchen'),
    }

    expect(
      ids(buildPickedSessionGroups(sessions, picked, query, ['ended-pm'])),
    ).toEqual(expected)
  },
)
