import { describe, expect, it } from 'vitest'

import {
  buildNavRepositories,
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
    parentFolds: new Map(),
    ...options,
  })
}

// One line per row: indented by depth, with the parent caret and ✓ for done.
function outline(repositories: NavRepository[]) {
  return repositories.flatMap((repository) => [
    `${repository.collapsed ? '▸' : '▾'} ${repository.label} ${String(repository.needsActionCount)}`,
    ...repository.rows.map((row) => {
      const indent = '  '.repeat(row.depth + 1)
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
      category: 'needs_action',
      ancestorSessionIds: ['root', 'gone'],
    }),
    session('orphan', {
      repo: 'sample/workshop',
      ancestorSessionIds: ['gone'],
    }),
  ])

  expect(outline(rows)).toEqual([
    '▾ garden 1',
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

it('lists long-idle sessions with the rest, in the same order', () => {
  const rows = build(
    [
      session('recent'),
      session('asking', { category: 'needs_action', elapsedSeconds: 30 * DAY }),
      session('idle', { elapsedSeconds: 30 * DAY }),
      session('idle-child', {
        elapsedSeconds: 30 * DAY,
        ancestorSessionIds: ['idle'],
      }),
    ],
    { parentFolds: new Map([['idle', false]]) },
  )

  expect(outline(rows)).toEqual([
    '▾ garden 1',
    '  asking',
    '  recent',
    '  ▾ idle',
    '    idle-child',
  ])
})

describe('the open session', () => {
  const family = [
    session('parent'),
    session('child', { ancestorSessionIds: ['parent'] }),
    session('grandchild', { ancestorSessionIds: ['parent', 'child'] }),
  ]

  it.each([
    {
      place: 'right under its collapsed repository',
      open: 'grandchild',
      collapsedRepositories: ['sample/garden'],
      parentFolds: {},
      expected: ['▸ garden 0', '  grandchild'],
    },
    {
      place: 'one level under its collapsed ancestor',
      open: 'grandchild',
      collapsedRepositories: [],
      parentFolds: { parent: true },
      expected: ['▾ garden 0', '  ▸ parent', '    grandchild'],
    },
  ])(
    'is shown $place',
    ({ open, collapsedRepositories, parentFolds, expected }) => {
      const rows = build(family, {
        openSession: family.find((item) => item.id === open),
        collapsedRepositories: new Set(collapsedRepositories),
        parentFolds: new Map(Object.entries(parentFolds)),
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

describe('a parent with children', () => {
  const parent = session('parent')
  const child = (overrides: Partial<Session> = {}) =>
    session('child', { ancestorSessionIds: ['parent'], ...overrides })
  const grandchild = (overrides: Partial<Session> = {}) =>
    session('grandchild', {
      ancestorSessionIds: ['parent', 'child'],
      ...overrides,
    })

  it.each([
    {
      state: 'closed while its children need no answer',
      sessions: [parent, child(), grandchild()],
      open: undefined,
      parentFolds: {},
      expected: ['▾ garden 0', '  ▸ parent'],
    },
    {
      state: 'open down to a descendant that needs action',
      sessions: [parent, child(), grandchild({ category: 'needs_action' })],
      open: undefined,
      parentFolds: {},
      expected: ['▾ garden 1', '  ▾ parent', '    ▾ child', '      grandchild'],
    },
    {
      state: 'open when it is the open conversation',
      sessions: [parent, child(), grandchild()],
      open: 'parent',
      parentFolds: {},
      expected: ['▾ garden 0', '  ▾ parent', '    ▸ child'],
    },
    {
      state: 'open down to the open conversation',
      sessions: [parent, child(), grandchild()],
      open: 'grandchild',
      parentFolds: {},
      expected: ['▾ garden 0', '  ▾ parent', '    ▾ child', '      grandchild'],
    },
    {
      state: 'open to a long-idle child that needs action',
      sessions: [
        parent,
        child({ category: 'needs_action', elapsedSeconds: 30 * DAY }),
      ],
      open: undefined,
      parentFolds: {},
      expected: ['▾ garden 1', '  ▾ parent', '    child'],
    },
    {
      state: 'kept closed by hand despite a child that needs action',
      sessions: [parent, child({ category: 'needs_action' })],
      open: undefined,
      parentFolds: { parent: true },
      expected: ['▾ garden 1', '  ▸ parent'],
    },
    {
      state: 'kept open by hand while its children need no answer',
      sessions: [parent, child(), grandchild()],
      open: undefined,
      parentFolds: { parent: false },
      expected: ['▾ garden 0', '  ▾ parent', '    ▸ child'],
    },
  ])('is $state', ({ sessions, open, parentFolds, expected }) => {
    const rows = build(sessions, {
      openSession: sessions.find((item) => item.id === open),
      parentFolds: new Map(Object.entries(parentFolds)),
    })

    expect(outline(rows)).toEqual(expected)
  })
})

it('sorts a category it does not know with Done', () => {
  const rows = build([
    session('unknown', { category: 'sample_category' }),
    session('working', { elapsedSeconds: 60 }),
  ])

  expect(outline(rows)).toEqual(['▾ garden 0', '  working', '  unknown'])
})
