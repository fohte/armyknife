import { describe, expect, it } from 'vitest'

import {
  buildCommandPaletteGroups,
  paletteSearchHits,
  splitScopePrefix,
} from '#command-palette-model'
import { itemMarkedText } from '#components/command-palette-item'
import { mark, type Marked, markedSegments } from '#search-highlight'
import { matchSessionRow } from '#session-row-match'
import type { Session, SessionTask } from '#types'

function session(overrides: Partial<Session> = {}): Session {
  return {
    id: 'sample',
    category: 'in_progress',
    isPaused: false,
    kind: null,
    title: 'Tidy up',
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

function search(query: string, list: readonly Session[], openId?: string) {
  const groups = buildCommandPaletteGroups(list, query, 'all', [], openId)
  const hits = paletteSearchHits(groups, splitScopePrefix(query).rest)
  return groups.flatMap((group) =>
    group.items.map((item) => ({ item, hits: hits.get(item.id) ?? [] })),
  )
}

function brackets(marked: Marked) {
  return markedSegments(marked)
    .map(({ text, isMatch }) => (isMatch ? `[${text}]` : text))
    .join('')
}

function sessionRow(query: string, overrides: Partial<Session>) {
  const target = session(overrides)
  return search(query, [target]).flatMap(({ item, hits }) =>
    item.type === 'session' ? [{ target, hits }] : [],
  )
}

it.each([
  {
    name: 'half-width kana',
    query: 'ﾚｼﾋﾟ',
    title: 'レシピの並べ替え',
    expected: '[レシピ]の並べ替え',
  },
  {
    name: 'a left-out separator',
    query: 'oventimer',
    title: 'Set the oven-timer',
    expected: 'Set the [oven-timer]',
  },
  {
    name: 'several places in one text',
    query: 'mop',
    title: 'Mop the mop',
    expected: '[Mop] the [mop]',
  },
  {
    name: 'two letters inside a word',
    query: 'pm',
    title: 'PM of development',
    expected: '[PM] of development',
  },
  {
    name: 'words that overlap',
    query: 'oven vent',
    title: 'Check the ovent',
    expected: 'Check the [ovent]',
  },
  {
    name: 'a typo',
    query: 'seedlngs',
    title: 'Water the seedlings',
    expected: 'Water the [seedlings]',
  },
  {
    name: 'half-width kana in the title',
    query: 'レシピ',
    title: 'ﾚｼﾋﾟの並べ替え',
    expected: '[ﾚｼﾋﾟ]の並べ替え',
  },
  {
    name: 'a match after a run of separators',
    query: 'oven',
    title: 'Fix -- the oven',
    expected: 'Fix -- the [oven]',
  },
])('highlights $name', ({ query, title, expected }) => {
  expect(
    sessionRow(query, { title }).map(({ hits }) => brackets(mark(hits, title))),
  ).toEqual([expected])
})

it('does not highlight a typo when the word is written elsewhere', () => {
  const title = 'Print the times sheet'
  const branch = 'timer'

  expect(
    sessionRow('timer', { title, branch }).map(({ hits }) => ({
      title: brackets(mark(hits, title)),
      branch: brackets(mark(hits, branch)),
    })),
  ).toEqual([{ title, branch: '[timer]' }])
})

const knives = task('knives', 11, 'Sharpen knives')
const kettle = task('kettle', 22, 'Descale kettle')
const filter = task('filter', 33, 'Descale the kettle filter')

const hidden = { task: null, role: null, state: null, project: null }

it.each<{
  name: string
  query: string
  overrides: Partial<Session>
  expected: ReturnType<typeof matchSessionRow>
}>([
  {
    name: 'the role',
    query: 'research',
    overrides: { workType: 'research' },
    expected: { ...hidden, role: 'research' },
  },
  {
    name: 'the navigation label of the role',
    query: 'pm',
    overrides: { workType: 'project-management', workTypeNavLabel: 'PM' },
    expected: { ...hidden, role: 'PM' },
  },
  {
    name: 'the state and the project',
    query: 'waiting billing',
    overrides: { category: 'waiting', project: 'Billing' },
    expected: { ...hidden, state: 'Waiting', project: 'Billing' },
  },
  {
    name: 'nothing when the title has the words',
    query: 'research waiting billing',
    overrides: {
      title: 'Research waiting on billing',
      workType: 'research',
      category: 'waiting',
      project: 'Billing',
    },
    expected: hidden,
  },
  {
    name: 'nothing when the repository and the branch have the words',
    query: 'billing research',
    overrides: {
      repo: 'example/billing',
      branch: 'research',
      workType: 'research',
      project: 'Billing week',
    },
    expected: hidden,
  },
  {
    name: 'nothing when the shown task has the word',
    query: 'kettle',
    overrides: { task: kettle, project: 'kettle week' },
    expected: { ...hidden, task: kettle },
  },
  {
    name: 'nothing that the swapped task explains',
    query: 'filter kettle',
    overrides: {
      task: knives,
      tasks: [knives, filter],
      project: 'kettle week',
    },
    expected: { ...hidden, task: filter },
  },
])('spells out $name', ({ query, overrides, expected }) => {
  expect(
    sessionRow(query, overrides).map(({ target, hits }) =>
      matchSessionRow(target, hits),
    ),
  ).toEqual([expected])
})

it.each([
  { name: 'the first of a tie', query: 'descale', expected: kettle },
  {
    name: 'the one with more words',
    query: 'descale filter',
    expected: filter,
  },
  { name: 'none for a number shown', query: 'tq-11', expected: knives },
  { name: 'one found by number', query: 'tq-33', expected: filter },
  { name: 'none when the title has the word', query: 'tidy', expected: knives },
  // The project explains the word, so the task stays.
  {
    name: 'none for a word of the project',
    query: 'descale',
    project: 'descale week',
    expected: knives,
  },
])('shows the hidden task: $name', ({ query, project = 'home', expected }) => {
  const overrides = { task: knives, tasks: [knives, kettle, filter], project }

  expect(
    sessionRow(query, overrides).map(
      ({ target, hits }) => matchSessionRow(target, hits).task,
    ),
  ).toEqual([expected])
})

it.each(['waiting', 'to-do', 'stopped'])(
  'finds a session by the name of its status icon: %s',
  (query) => {
    const list = [
      session({ id: 'waiting', category: 'waiting' }),
      session({ id: 'to-do', category: 'needs_action', kind: 'Todo' }),
      session({ id: 'stopped', category: 'needs_action' }),
    ]

    expect(search(query, list).map(({ item }) => item.id)).toEqual([query])
  },
)

describe('rows other than sessions', () => {
  const alerts = task('alerts', 2048, 'Raise alerts')
  const list = [session({ task: alerts, project: 'kitchen' })]

  function rows(query: string, sessions = list, openId?: string) {
    return search(query, sessions, openId).flatMap(({ item, hits }) => {
      if (item.type === 'session') return []
      const { title, subtitle } = itemMarkedText(item, hits)
      return [[item.type, brackets(title), brackets(subtitle)]]
    })
  }

  it.each([
    {
      name: 'the matched digits',
      query: '#20',
      expected: [['task', 'tq-[20]48 Raise alerts', 'P1 · 1 session']],
    },
    {
      name: 'the repository that only a task row matched',
      query: '#raise pantry',
      expected: [
        ['task', 'tq-2048 [Raise] alerts', 'P1 · 1 session · example/[pantry]'],
      ],
    },
    {
      name: 'the project that only a task row matched',
      query: '#raise kitchen',
      expected: [
        ['task', 'tq-2048 [Raise] alerts', 'P1 · 1 session · [kitchen]'],
      ],
    },
    {
      name: 'the project after the repository of a task',
      query: '#raise kitchen pantry',
      expected: [
        [
          'task',
          'tq-2048 [Raise] alerts',
          'P1 · 1 session · example/[pantry] · [kitchen]',
        ],
      ],
    },
    {
      name: 'the repository of a project',
      query: '@pantry',
      expected: [
        ['project', 'kitchen', '1 sessions · 0 need action · example/[pantry]'],
      ],
    },
  ])('highlight $name', ({ query, expected }) => {
    expect(rows(query)).toEqual(expected)
  })

  it('name no repository or project for a word of the task title', () => {
    const sessions = [
      session({ task: alerts, repo: 'example/alerts', project: 'alerts' }),
    ]

    expect(rows('#alerts', sessions)).toEqual([
      ['task', 'tq-2048 Raise [alerts]', 'P1 · 1 session'],
    ])
  })

  it('leave the session title of the close command as it is', () => {
    const sessions = [session({ title: 'Tidy this' })]

    expect(rows('>close this', sessions, 'sample')).toEqual([
      [
        'command',
        '[Close] [this] session',
        'Tidy this · Working · Asks before closing',
      ],
    ])
  })
})

it('highlights nothing without words', () => {
  const groups = buildCommandPaletteGroups([session()], '', 'all', [])

  expect(paletteSearchHits(groups, '')).toEqual(new Map())
})
