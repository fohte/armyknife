import { describe, expect, it } from 'vitest'

import { visibleCandidateGroups } from '#components/wait-palette-groups'
import type { WaitCandidate } from '#components/wait-palette-types'
import type { Session } from '#types'
import {
  rankLinkableTasks,
  searchWaitCandidates,
  serverQuery,
} from '#wait-palette-search'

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
      ...(value.task === null ? {} : { reference: value.task.id }),
    },
  }
}

const ovenSession = waitable({
  ...session('baking', 'Bake the bread'),
  task: {
    id: 'oven',
    number: 31,
    title: 'Calibrate the oven timer',
    priority: null,
  },
})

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
    { query: '12', expected: ['pull_request:lamp'] },
    { query: 'tq-12', expected: [] },
    { query: 'open', expected: ['pull_request:lamp'] },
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

  it('forgives no typo when tq matched a task', () => {
    const parts = task('parts', 34, 'Order parts')
    expect(
      search('lamp', {
        relatedCandidates: [task('marinate', 35, 'Marinate the lamb')],
        searchRecords: [parts],
        sessions: [waitable(session('cook', 'Cook the lamb'))],
      }),
    ).toEqual(['task:parts'])
  })

  it('shows a related task that only tq matched as a related one', () => {
    const related = { ...shelves, parentTaskNumber: 30 }
    expect(
      searchWaitCandidates({
        text: 'cupboard',
        taskOnly: false,
        relatedCandidates: [related],
        searchRecords: [shelves],
        sessions: [],
        ownTaskId: null,
        recentSessionIds: [],
      }),
    ).toEqual([
      {
        ...related,
        hits: [
          {
            term: {
              raw: 'cupboard',
              text: 'cupboard',
              joined: 'cupboard',
              number: null,
              tqNumber: false,
            },
            typos: false,
          },
        ],
      },
    ])
  })

  it('keeps the given order of equal matches, whatever the title length', () => {
    const long = task('long', 36, 'Polish the copper kettle')
    const short = task('short', 37, 'Polish the pan')
    expect(search('polish', { relatedCandidates: [long, short] })).toEqual([
      'task:long',
      'task:short',
    ])
  })

  it('searches only the tasks when limited to them', () => {
    expect(search('', { taskOnly: true })).toEqual([
      'task:oven',
      'task:shelves',
    ])
  })

  it("leaves out the session's own task and the sessions on it", () => {
    expect(
      search('', {
        searchRecords: [oven],
        sessions: [ovenSession],
        ownTaskId: 'oven',
      }),
    ).toEqual(['task:shelves', 'pull_request:lamp'])
  })

  it.each([
    {
      name: 'a matching session stands for its task under All',
      text: 'calibrate',
      scope: 'all' as const,
      related: [oven],
      expected: ['session:baking'],
    },
    {
      name: 'the task stays under the task tab',
      text: 'calibrate',
      scope: 'tasks' as const,
      related: [oven],
      expected: ['task:oven'],
    },
    {
      name: 'a related session keeps the task row',
      text: 'calibrate',
      scope: 'all' as const,
      related: [oven, ovenSession.candidate],
      expected: ['task:oven', 'session:baking'],
    },
    {
      name: 'a search by number keeps the task row',
      text: '31',
      scope: 'all' as const,
      related: [oven],
      expected: ['task:oven', 'session:baking'],
    },
    {
      name: 'a search by tq number keeps the task row',
      text: 'tq-31',
      scope: 'all' as const,
      related: [oven],
      expected: ['task:oven', 'session:baking'],
    },
  ])('$name', ({ text, scope, related, expected }) => {
    const candidates = searchWaitCandidates({
      text,
      taskOnly: false,
      relatedCandidates: related,
      searchRecords: [],
      sessions: [ovenSession],
      ownTaskId: null,
      recentSessionIds: [],
    })

    expect(
      visibleCandidateGroups({
        searching: true,
        scope,
        candidates,
        relatedCandidates: related,
        recentCandidates: [],
      }).flatMap((group) => group.candidates.map(({ id }) => id)),
    ).toEqual(expected)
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

it('keeps the order of equally matching tasks to link', () => {
  expect(rankLinkableTasks([kitchen, pantry], 'the')).toEqual([kitchen, pantry])
})

it.each([
  { input: 'tq 31', expected: '31' },
  { input: 'ｔｑー３１', expected: '31' },
  { input: 'tq-31', expected: '31' },
  { input: 'ｏｖｅｎ　ｔｉｍｅｒ', expected: 'oven timer' },
  { input: 'oven 31', expected: 'oven 31' },
])('sends $input to tq as $expected', ({ input, expected }) => {
  expect(serverQuery(input)).toEqual(expected)
})
