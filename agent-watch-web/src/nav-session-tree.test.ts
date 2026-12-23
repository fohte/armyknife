import { describe, expect, it } from 'vitest'

import {
  buildNavRepositories,
  countStaleSessions,
  type NavRepository,
  type NavSessionTreeOptions,
  navStarredSessions,
} from '#nav-session-tree'
import type { Session } from '#types'

const DAY = 24 * 60 * 60

function session(id: string, overrides: Partial<Session> = {}): Session {
  return {
    id,
    engine: 'claude',
    workType: 'development',
    workTypeDisplay: { icon: 'code', color: null },
    category: 'in_progress',
    isPaused: false,
    kind: null,
    title: id,
    preview: null,
    elapsedSeconds: 0,
    unread: false,
    task: null,
    repo: 'sample/garden',
    project: 'sample project',
    parent: null,
    ancestorSessionIds: [],
    pullRequest: null,
    ...overrides,
  }
}

function build(
  sessions: Session[],
  options: Partial<NavSessionTreeOptions> = {},
) {
  return buildNavRepositories({
    sessions,
    openSession: undefined,
    ageSeconds: (item) => item.elapsedSeconds,
    collapsedRepositories: new Set(),
    collapsedParents: new Set(),
    expandedMores: new Set(),
    expandedDelegates: new Set(),
    ...options,
  })
}

// One line per row: indented by depth, with the parent caret and ✓ for done.
function outline(repositories: NavRepository[]) {
  return repositories.flatMap((repository) => [
    `${repository.collapsed ? '▸' : '▾'} ${repository.label} ${String(repository.needsActionCount)}`,
    ...repository.rows.map((row) => {
      const indent = '  '.repeat(row.depth + 1)
      if (row.type === 'more') return `${indent}${String(row.count)} more`
      if (row.type === 'less') return `${indent}Show less`
      if (row.type === 'delegates') {
        return `${indent}${row.expanded ? '▾' : '▸'} ${String(row.count)} delegates`
      }
      const caret = row.hasChildren ? (row.collapsed ? '▸ ' : '▾ ') : ''
      const ended = row.session.category === 'done' ? ' ✓' : ''
      return `${indent}${caret}${row.session.id}${ended}`
    }),
  ])
}

it('orders repositories by name and adds the org only to shared names', () => {
  const rows = build([
    session('none', { repo: '' }),
    session('beta', { repo: 'two/beta' }),
    session('other-alpha', { repo: 'two/alpha' }),
    session('alpha', { repo: 'one/alpha' }),
    session('delta', { repo: 'one/delta' }),
  ])

  expect(outline(rows)).toEqual([
    '▾ one/alpha 0',
    '  alpha',
    '▾ two/alpha 0',
    '  other-alpha',
    '▾ beta 0',
    '  beta',
    '▾ delta 0',
    '  delta',
    '▾ No repository 0',
    '  none',
  ])
})

it('places a child under its nearest listed ancestor, across repositories', () => {
  const rows = build([
    session('root'),
    session('grandchild', {
      repo: 'sample/workshop',
      ancestorSessionIds: ['root', 'gone'],
    }),
    session('orphan', {
      repo: 'sample/workshop',
      ancestorSessionIds: ['gone'],
    }),
  ])

  expect(outline(rows)).toEqual([
    '▾ garden 0',
    '  ▾ root',
    '    grandchild',
    '▾ workshop 0',
    '  orphan',
  ])
})

it('orders by category then recency, ranking a parent by its subtree', () => {
  const rows = build([
    session('later', { category: 'later' }),
    session('waiting', { category: 'waiting' }),
    session('older-working', { elapsedSeconds: 60 }),
    session('newer-working'),
    session('done-parent', { category: 'done' }),
    session('asking-child', {
      category: 'needs_action',
      ancestorSessionIds: ['done-parent'],
    }),
  ])

  expect(outline(rows)).toEqual([
    '▾ garden 1',
    '  ▾ done-parent ✓',
    '    asking-child',
    '  newer-working',
    '  older-working',
    '  waiting',
    '  later',
  ])
})

const staleFamily = [
  session('recent', { elapsedSeconds: 3 * DAY - 1 }),
  session('stale', { category: 'needs_action', elapsedSeconds: 3 * DAY }),
  session('stale-child', {
    elapsedSeconds: 4 * DAY,
    ancestorSessionIds: ['stale'],
  }),
  session('parent', { elapsedSeconds: 5 * DAY }),
  session('fresh-child', { ancestorSessionIds: ['parent'] }),
  session('old-child', {
    elapsedSeconds: 5 * DAY,
    ancestorSessionIds: ['parent'],
  }),
]

describe('sessions idle for three days', () => {
  it.each([
    {
      state: 'folded into N more, counting their descendants',
      expandedMores: [],
      expected: [
        '▾ garden 1',
        '  ▾ parent',
        '    fresh-child',
        '    1 more',
        '  recent',
        '  2 more',
      ],
    },
    {
      state: 'listed above Show less once expanded',
      expandedMores: ['repo:sample/garden'],
      expected: [
        '▾ garden 1',
        '  ▾ stale',
        '    stale-child',
        '  ▾ parent',
        '    fresh-child',
        '    1 more',
        '  recent',
        '  Show less',
      ],
    },
  ])('are $state', ({ expandedMores, expected }) => {
    const rows = build(staleFamily, {
      expandedMores: new Set(expandedMores),
    })

    expect(outline(rows)).toEqual(expected)
  })

  it('are counted by the number that changes as time passes', () => {
    expect(
      countStaleSessions(staleFamily, (item) => item.elapsedSeconds),
    ).toEqual(4)
  })
})

describe('the open session', () => {
  const family = [
    session('parent'),
    session('child', { ancestorSessionIds: ['parent'] }),
    session('grandchild', { ancestorSessionIds: ['parent', 'child'] }),
    session('stale', { elapsedSeconds: 3 * DAY }),
    session('staler', { elapsedSeconds: 4 * DAY }),
  ]

  it.each([
    {
      place: 'just before N more, outside its count',
      open: 'stale',
      collapsedRepositories: [],
      collapsedParents: [],
      expected: [
        '▾ garden 0',
        '  ▾ parent',
        '    ▾ child',
        '      grandchild',
        '  stale',
        '  1 more',
      ],
    },
    {
      place: 'right under its collapsed repository',
      open: 'grandchild',
      collapsedRepositories: ['sample/garden'],
      collapsedParents: [],
      expected: ['▸ garden 0', '  grandchild'],
    },
    {
      place: 'one level under its collapsed ancestor',
      open: 'grandchild',
      collapsedRepositories: [],
      collapsedParents: ['parent'],
      expected: ['▾ garden 0', '  ▸ parent', '    grandchild', '  2 more'],
    },
  ])(
    'is shown $place',
    ({ open, collapsedRepositories, collapsedParents, expected }) => {
      const rows = build(family, {
        openSession: family.find((item) => item.id === open),
        collapsedRepositories: new Set(collapsedRepositories),
        collapsedParents: new Set(collapsedParents),
      })

      expect(outline(rows)).toEqual(expected)
    },
  )

  const ended = session('ended', {
    isEnded: true,
    isToday: true,
    category: 'needs_action',
    ancestorSessionIds: ['parent'],
  })

  it.each([
    { source: 'listed', sessions: [session('parent'), ended] },
    { source: 'unlisted', sessions: [session('parent')] },
  ])(
    'keeps a ✓ row in place when it has ended and is $source',
    ({ sessions }) => {
      const snapshot = () => ({
        rows: outline(build(sessions, { openSession: ended })),
        starred: navStarredSessions(sessions, ended),
      })

      expect(snapshot()).toEqual({
        rows: ['▾ garden 0', '  ▾ parent', '    ended ✓'],
        starred: [{ ...ended, category: 'done', unread: false }],
      })
    },
  )

  it('drops the ended row once another conversation is open', () => {
    expect(outline(build([session('parent'), ended]))).toEqual([
      '▾ garden 0',
      '  parent',
    ])
  })
})

describe('delegates', () => {
  const delegate = (id: string, overrides: Partial<Session> = {}) =>
    session(id, {
      isDelegate: true,
      ancestorSessionIds: ['parent'],
      ...overrides,
    })
  const family = [
    session('parent'),
    session('handover', {
      category: 'later',
      ancestorSessionIds: ['parent'],
    }),
    delegate('asking', { category: 'needs_action' }),
    delegate('working'),
    delegate('waiting', { category: 'waiting' }),
    delegate('later', { category: 'later' }),
    delegate('done', { category: 'done' }),
    session('hidden-child', { ancestorSessionIds: ['parent', 'working'] }),
    delegate('asked-for', { category: 'waiting' }),
    session('asking-grandchild', {
      category: 'needs_action',
      ancestorSessionIds: ['parent', 'asked-for'],
    }),
    delegate('idle', { elapsedSeconds: 3 * DAY }),
    session('rootless', { isDelegate: true }),
  ]

  it.each([
    {
      state: 'folded into one row between the other children and N more',
      open: undefined,
      expandedDelegates: [],
      collapsedParents: [],
      expandedMores: [],
      expected: [
        '▾ garden 2',
        '  ▾ parent',
        '    ▾ asked-for',
        '      asking-grandchild',
        '    asking',
        '    handover',
        '    ▸ 4 delegates',
        '    1 more',
        '  rootless',
      ],
    },
    {
      state: 'listed one level deeper once expanded, except the open one',
      open: 'waiting',
      expandedDelegates: ['parent'],
      collapsedParents: [],
      expandedMores: [],
      expected: [
        '▾ garden 2',
        '  ▾ parent',
        '    ▾ asked-for',
        '      asking-grandchild',
        '    asking',
        '    waiting',
        '    handover',
        '    ▾ 3 delegates',
        '      ▾ working',
        '        hidden-child',
        '      later',
        '      done ✓',
        '    1 more',
        '  rootless',
      ],
    },
    {
      state: 'kept out of the row by an open descendant',
      open: 'hidden-child',
      expandedDelegates: [],
      collapsedParents: [],
      expandedMores: [],
      expected: [
        '▾ garden 2',
        '  ▾ parent',
        '    ▾ asked-for',
        '      asking-grandchild',
        '    asking',
        '    ▾ working',
        '      hidden-child',
        '    handover',
        '    ▸ 3 delegates',
        '    1 more',
        '  rootless',
      ],
    },
    {
      state: 'left ungrouped among the idle sessions of an expanded N more',
      open: undefined,
      expandedDelegates: [],
      collapsedParents: [],
      expandedMores: ['parent:parent'],
      expected: [
        '▾ garden 2',
        '  ▾ parent',
        '    ▾ asked-for',
        '      asking-grandchild',
        '    asking',
        '    idle',
        '    handover',
        '    ▸ 4 delegates',
        '    Show less',
        '  rootless',
      ],
    },
    {
      state: 'hidden with their collapsed parent',
      open: undefined,
      expandedDelegates: ['parent'],
      collapsedParents: ['parent'],
      expandedMores: [],
      expected: ['▾ garden 2', '  ▸ parent', '  rootless'],
    },
  ])(
    'are $state',
    ({
      open,
      expandedDelegates,
      collapsedParents,
      expandedMores,
      expected,
    }) => {
      const rows = build(family, {
        openSession: family.find((item) => item.id === open),
        expandedDelegates: new Set(expandedDelegates),
        collapsedParents: new Set(collapsedParents),
        expandedMores: new Set(expandedMores),
      })

      expect(outline(rows)).toEqual(expected)
    },
  )
})

it('sorts a category it does not know with Done', () => {
  const rows = build([
    session('unknown', { category: 'sample_category' }),
    session('working', { elapsedSeconds: 60 }),
  ])

  expect(outline(rows)).toEqual(['▾ garden 0', '  working', '  unknown'])
})
