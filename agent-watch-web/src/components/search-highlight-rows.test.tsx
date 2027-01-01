import { renderToStaticMarkup } from 'react-dom/server'
import { describe, expect, it } from 'vitest'

import { SessionDirectoryList } from '#components/session-directory-list'
import { WaitPaletteCandidateGroup } from '#components/wait-palette-candidates'
import { WaitPaletteTaskList } from '#components/wait-palette-task-list'
import type { WaitCandidate } from '#components/wait-palette-types'
import { searchDirectories } from '#directory-search'
import type { SessionDirectory } from '#new-session-api'
import type { Session } from '#types'
import { rankLinkableTasks, searchWaitCandidates } from '#wait-palette-search'

const noop = () => undefined

// The highlighted texts of each row, keyed by `keys` in the order of the rows.
function marksByRow(markup: string, keys: readonly string[]) {
  const rows = markup.split('role="option"').slice(1)
  return Object.fromEntries(
    rows.map((row, index) => [
      keys[index] ?? '',
      Array.from(
        row.matchAll(/<mark class="search-match">([^<]*)<\/mark>/g),
        (match) => String(match[1]),
      ),
    ]),
  )
}

function waitMarks({
  text,
  taskOnly = false,
  relatedCandidates = [],
  searchRecords = [],
  sessions = [],
  selectedIds = [],
  isMobile = false,
}: {
  text: string
  taskOnly?: boolean
  relatedCandidates?: readonly WaitCandidate[]
  searchRecords?: readonly WaitCandidate[]
  sessions?: readonly Session[]
  selectedIds?: readonly string[]
  isMobile?: boolean
}) {
  const candidates = searchWaitCandidates({
    text,
    taskOnly,
    relatedCandidates,
    searchRecords,
    sessions: sessions.map((session) => ({
      session,
      candidate: {
        id: `session:${session.id}`,
        kind: 'session',
        title: session.title,
        status: session.category.replaceAll('_', ' '),
        disabled: session.task === null,
        sessionDetails: session,
      },
    })),
    ownTaskId: null,
    recentSessionIds: [],
  })
  return marksByRow(
    renderToStaticMarkup(
      <WaitPaletteCandidateGroup
        activeCandidateId={null}
        candidates={candidates}
        isMobile={isMobile}
        selectedIds={selectedIds}
        title="RESULTS"
      />,
    ),
    candidates.map(({ id }) => id),
  )
}

const records: readonly WaitCandidate[] = [
  {
    id: 'task:oven',
    kind: 'task',
    number: 23,
    title: 'Calibrate the oven timer',
    priority: 1,
    status: 'todo',
  },
  {
    id: 'pull_request:lamp',
    kind: 'pull-request',
    number: 23,
    title: 'Stop running merged lamps on tq-23',
    repository: 'example/lantern',
    ciState: 'InProgress',
    status: 'open',
  },
  {
    id: 'issue:bell',
    kind: 'issue',
    number: 12,
    title: 'Keep merged bells running',
    repository: 'example/belfry',
    status: 'open',
  },
]

describe('highlighting what to wait for', () => {
  it.each([
    {
      name: 'a word of a title',
      text: 'oven',
      expected: { 'task:oven': ['oven'] },
    },
    {
      name: 'a number of a task, a PR and a title',
      text: '23',
      expected: { 'task:oven': ['23'], 'pull_request:lamp': ['23', '23'] },
    },
    {
      name: 'a tq number, which is not the number of a PR',
      text: 'tq-23',
      expected: { 'task:oven': ['23'], 'pull_request:lamp': ['tq-23'] },
    },
    {
      name: 'a repository',
      text: 'lantern',
      expected: { 'pull_request:lamp': ['lantern'] },
    },
    {
      name: 'words that the second line also has, unsearched',
      text: 'running merged',
      expected: {
        'pull_request:lamp': ['running', 'merged'],
        'issue:bell': ['merged', 'running'],
      },
    },
    {
      name: 'a mistyped word',
      text: 'ovne',
      expected: { 'task:oven': ['oven'] },
    },
    {
      name: 'a full-width word',
      text: 'ＯＶＥＮ',
      expected: { 'task:oven': ['oven'] },
    },
  ])('highlights $name', ({ text, expected }) => {
    expect(waitMarks({ text, relatedCandidates: records })).toEqual(expected)
  })

  it('highlights no typo in a task that tq found by text not shown', () => {
    const pantry: WaitCandidate = {
      id: 'task:pantry',
      kind: 'task',
      number: 24,
      title: 'Label the pantry',
      status: 'todo',
    }

    expect(waitMarks({ text: 'labels', searchRecords: [pantry] })).toEqual({
      'task:pantry': [],
    })
  })

  it('highlights nothing when only `#` is typed', () => {
    expect(
      waitMarks({ text: '', taskOnly: true, relatedCandidates: records }),
    ).toEqual({ 'task:oven': [] })
  })
})

function session(overrides: Partial<Session>): Session {
  return {
    id: 'baking',
    category: 'waiting',
    isPaused: false,
    kind: null,
    engine: 'codex',
    workType: 'pm',
    title: 'Bake the bread',
    preview: null,
    elapsedSeconds: 120,
    unread: false,
    task: null,
    repo: 'example/garden',
    project: 'orchard',
    parent: null,
    ancestorSessionIds: [],
    pullRequest: null,
    ...overrides,
  }
}

const flour = { id: 'flour', number: 40, title: 'Order flour', priority: null }
const oven = {
  id: 'oven',
  number: 31,
  title: 'Calibrate the oven timer',
  priority: null,
}
const sessions = [
  session({ task: flour, tasks: [flour, oven] }),
  session({ id: 'fence', title: 'Paint the fence' }),
]

describe.each([
  { device: 'PC', isMobile: false },
  { device: 'iPhone', isMobile: true },
])('highlighting the sessions to wait for on $device', ({ isMobile }) => {
  it('adds the state, role and project to a selected and a disabled row', () => {
    expect(
      waitMarks({
        text: 'waiting pm orchard',
        sessions,
        selectedIds: ['session:baking'],
        isMobile,
      }),
    ).toEqual({
      'session:baking': ['Waiting', 'pm', 'orchard'],
      'session:fence': ['Waiting', 'pm', 'orchard'],
    })
  })

  it('shows a hidden task that matched', () => {
    expect(waitMarks({ text: 'calibrate', sessions, isMobile })).toEqual({
      'session:baking': ['Calibrate'],
    })
  })

  it('highlights nothing for a match on the engine', () => {
    expect(waitMarks({ text: 'codex', sessions, isMobile })).toEqual({
      'session:baking': [],
      'session:fence': [],
    })
  })
})

const tasks = [
  {
    id: 'shelves',
    number: 23,
    title: 'Outline the pantry shelves',
    priority: 1,
    project: 'pantry',
    updatedAt: null,
  },
  { id: 'plants', number: 58, title: 'Water the plants', updatedAt: null },
]

it.each([
  {
    name: 'the title and project',
    query: 'pantry',
    expected: { shelves: ['pantry', 'pantry'], plants: [] },
  },
  {
    name: 'the number',
    query: 'tq-23',
    expected: { shelves: ['23'], plants: [] },
  },
  {
    name: 'no unsearched text',
    query: 'task p1',
    expected: { shelves: [], plants: [] },
  },
  {
    name: 'nothing without an input',
    query: '',
    expected: { shelves: [], plants: [] },
  },
])('highlights $name of a tq task to link', ({ query, expected }) => {
  const ranked = rankLinkableTasks(tasks, query)

  expect(
    marksByRow(
      renderToStaticMarkup(
        <WaitPaletteTaskList
          activeTaskId={null}
          isMobile={false}
          list={{ query, status: 'ready', tasks: ranked }}
          now={new Date('2026-01-10T12:00:00Z')}
          onCreate={noop}
          onLink={noop}
          onRetry={noop}
        />,
      ),
      ranked.map(({ id }) => id),
    ),
  ).toEqual(expected)
})

function directory(
  name: string,
  source: SessionDirectory['source'] = 'repo',
): SessionDirectory {
  return {
    path: `/home/sample/ghq/github.com/example/${name}`,
    displayPath: `~/ghq/github.com/example/${name}`,
    source,
  }
}

const directories = [
  directory('pantry', 'recent'),
  directory('oven_timer'),
  directory('home'),
]

function directoryMarks(
  query: string,
  {
    pathMatches = [],
    isMobile = false,
  }: { pathMatches?: SessionDirectory[]; isMobile?: boolean } = {},
) {
  const found = searchDirectories(directories, pathMatches, query)
  return marksByRow(
    renderToStaticMarkup(
      <SessionDirectoryList
        activeIndex={0}
        directories={found}
        idPrefix="directory"
        isLoading={false}
        isMobile={isMobile}
        onActiveIndexChange={noop}
        onSelect={noop}
        query={query}
      />,
    ),
    found.map(({ path }) => path.split('/').at(-1) ?? path),
  )
}

describe('highlighting directories', () => {
  it.each([
    {
      name: 'the name and the path',
      query: 'pantry',
      expected: { pantry: ['pantry', 'pantry'] },
    },
    {
      name: 'a word across the host and the owner',
      query: 'github.com/example',
      expected: {
        pantry: ['example', 'github.com/example'],
        oven_timer: ['example', 'github.com/example'],
        home: ['example', 'github.com/example'],
      },
    },
    {
      name: 'only the searched end of the path',
      query: 'home',
      expected: { home: ['home', 'home'] },
    },
    {
      name: 'a mistyped word',
      query: 'ovan',
      expected: { oven_timer: ['oven', 'oven'] },
    },
    {
      name: 'nothing without an input',
      query: '',
      expected: { pantry: [] },
    },
  ])('highlights $name', ({ query, expected }) => {
    expect(directoryMarks(query)).toEqual(expected)
  })

  it('highlights only the name on iPhone', () => {
    expect(directoryMarks('pantry', { isMobile: true })).toEqual({
      pantry: ['pantry'],
    })
  })

  it('highlights nothing in a typed path that exists', () => {
    const notes: SessionDirectory = {
      path: '/home/sample/notes',
      source: 'path',
    }

    expect(
      directoryMarks('/home/sample/notes', { pathMatches: [notes] }),
    ).toEqual({ notes: [] })
  })
})
