import { describe, expect, it } from 'vitest'

import type { WaitCandidate } from '#components/wait-palette-types'
import type { Session } from '#types'
import { rankLinkableTasks, searchWaitCandidates } from '#wait-palette-search'

function task(id: string, number: number, title: string): WaitCandidate {
  return {
    id: `task:${id}`,
    reference: id,
    kind: 'task',
    number,
    title,
    status: 'todo',
  }
}

const oven = task('oven', 31, 'Calibrate the oven timer')
const shelves = task('shelves', 32, 'Restock the shelves')
const lamp: WaitCandidate = {
  id: 'pull_request:lamp',
  reference: 'lamp',
  kind: 'pull-request',
  number: 12,
  title: 'ランプの色を直す',
  repository: 'example/lantern',
  status: 'open',
}

function session(id: string, title: string): Session {
  return {
    id,
    category: 'needs_action',
    isPaused: false,
    kind: null,
    engine: 'codex',
    title,
    preview: null,
    elapsedSeconds: 120,
    unread: false,
    task: null,
    repo: 'example/garden',
    project: 'home',
    parent: null,
    ancestorSessionIds: [],
    pullRequest: null,
  }
}

function waitable(value: Session) {
  return {
    session: value,
    candidate: {
      id: `session:${value.id}`,
      kind: 'session' as const,
      title: value.title,
      status: 'needs action',
    },
  }
}

function search(
  text: string,
  overrides: Partial<Parameters<typeof searchWaitCandidates>[0]> = {},
) {
  return searchWaitCandidates({
    text,
    taskOnly: false,
    relatedCandidates: [oven, shelves, lamp],
    searchRecords: [],
    sessions: [waitable(session('fence', 'Paint the fence'))],
    ownTaskId: null,
    recentSessionIds: [],
    ...overrides,
  }).map(({ id }) => id)
}

describe('searching what to wait for', () => {
  it.each([
    { query: 'timer oven', expected: ['task:oven'] },
    { query: 'lantern ランプ', expected: ['pull_request:lamp'] },
    { query: 'ＯＶＥＮ', expected: ['task:oven'] },
    { query: 'らんぷ', expected: ['pull_request:lamp'] },
    { query: 'ovne', expected: ['task:oven'] },
    { query: '31', expected: ['task:oven'] },
    { query: '#12', expected: ['pull_request:lamp'] },
    { query: 'tq-12', expected: [] },
    { query: 'codex', expected: ['session:fence'] },
    { query: 'needs action', expected: ['session:fence'] },
    { query: 'garden fence', expected: ['session:fence'] },
  ])('finds by $query', ({ query, expected }) => {
    expect(search(query)).toEqual(expected)
  })

  it('keeps the tasks only the server matched, after the ones matched here', () => {
    const pantry = task('pantry', 33, 'Label the pantry')
    expect(
      search('oven', {
        relatedCandidates: [],
        searchRecords: [shelves, pantry, oven],
      }),
    ).toEqual(['task:oven', 'task:shelves', 'task:pantry'])
  })

  it('lists the recently opened of two equal sessions first', () => {
    expect(
      search('fence', {
        sessions: [
          waitable(session('first', 'Paint the fence')),
          waitable(session('second', 'Paint the fence')),
        ],
        recentSessionIds: ['second'],
      }),
    ).toEqual(['session:second', 'session:first'])
  })
})

const kite = { id: 'kite', number: 41, title: 'Fly a kite', updatedAt: null }
const pantry = {
  id: 'pantry',
  number: 42,
  title: 'Restock the pantry',
  project: 'kitchen',
  updatedAt: null,
}
const kitchen = {
  id: 'kitchen',
  number: 43,
  title: 'Sweep the kitchen floor',
  updatedAt: null,
}

it.each([
  { query: '', expected: [kite, pantry, kitchen] },
  { query: 'pantry restock', expected: [pantry, kite, kitchen] },
  { query: 'kitchen', expected: [kitchen, pantry, kite] },
])('ranks the tasks to link without dropping any: $query', (params) => {
  expect(rankLinkableTasks([kite, pantry, kitchen], params.query)).toEqual(
    params.expected,
  )
})
