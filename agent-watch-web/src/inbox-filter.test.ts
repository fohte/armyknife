import { expect, it } from 'vitest'

import {
  filterInboxSessions,
  formatInboxFilterQuery,
  getInboxFilterKeyAt,
  getInboxFilterOptions,
  parseInboxFilterQuery,
} from '#inbox-filter'
import type { Session } from '#types'

const sessions: Session[] = [
  {
    id: 'sample-question',
    category: 'needs_action',
    isPaused: false,
    kind: 'Question',
    engine: 'claude',
    title: 'Check the request retry policy',
    preview: null,
    elapsedSeconds: 10,
    unread: true,
    task: {
      id: 'sample-task',
      number: 123,
      title: 'Improve request reliability',
      priority: 1,
    },
    repo: 'sample-org/service',
    project: 'web-app',
    parent: null,
    ancestorSessionIds: [],
    pullRequest: null,
  },
  {
    id: 'sample-review',
    category: 'later',
    isPaused: false,
    kind: 'Review',
    engine: 'codex',
    title: 'Review service changes',
    preview: null,
    elapsedSeconds: 20,
    unread: false,
    task: null,
    repo: 'sample-org/service',
    project: 'web-app',
    parent: null,
    ancestorSessionIds: [],
    pullRequest: null,
  },
  {
    id: 'sample-error',
    category: 'done',
    isPaused: false,
    kind: 'Error',
    engine: 'codex',
    title: 'Inspect the build error',
    preview: null,
    elapsedSeconds: 30,
    unread: false,
    task: {
      id: 'other-task',
      number: 123,
      title: 'Inspect build output',
      priority: null,
    },
    repo: 'sample-org/worker',
    project: 'api',
    parent: null,
    ancestorSessionIds: [],
    pullRequest: null,
  },
]

function sessionWithLinkedTasks(): Session {
  const session = sessions[0]
  if (session === undefined) {
    throw new Error('Expected the task filter fixture to contain a session')
  }

  return {
    ...session,
    tasks: [
      {
        id: 'primary-task',
        number: 123,
        title: 'Improve request reliability',
        priority: 1,
      },
      {
        id: 'linked-task',
        number: 456,
        title: 'Update delivery notes',
        priority: 2,
      },
    ],
  }
}

it.each([
  {
    query: 'project:web-app kind:review,question task:#123',
    expected: [
      { key: 'project', values: ['web-app'] },
      { key: 'kind', values: ['review', 'question'] },
      { key: 'task', values: ['#123'] },
    ],
  },
  {
    query: 'REPO:sample-org/service engine:codex',
    expected: [
      { key: 'repo', values: ['sample-org/service'] },
      { key: 'engine', values: ['codex'] },
    ],
  },
  { query: 'kind: , project:', expected: [] },
])('parses inbox filter query $query', ({ query, expected }) => {
  expect(parseInboxFilterQuery(query)).toEqual(expected)
})

it('applies OR values within a field and AND between fields without case sensitivity', () => {
  const filters = parseInboxFilterQuery('project:WEB-APP kind:question,REVIEW')

  expect(filterInboxSessions(sessions, filters)).toEqual(sessions.slice(0, 2))
})

it.each(['task:123', 'task:#123', 'task:tq-123', 'task:TQ-123'])(
  'finds the sessions of a task typed as %s',
  (query) => {
    expect(filterInboxSessions(sessions, parseInboxFilterQuery(query))).toEqual(
      [sessions[0], sessions[2]],
    )
  },
)

it('matches task numbers with or without the hash prefix and combines fields with AND', () => {
  const filters = parseInboxFilterQuery(
    'project:web-app kind:question task:123 repo:SAMPLE-ORG/SERVICE engine:claude',
  )

  expect(filterInboxSessions(sessions, filters)).toEqual([sessions[0]])
})

it('matches a session when a linked non-primary task matches', () => {
  const session = sessionWithLinkedTasks()
  expect(
    filterInboxSessions([session], parseInboxFilterQuery('task:456')),
  ).toEqual([session])
})

it('offers every linked task as a filter option', () => {
  const session = sessionWithLinkedTasks()

  expect(getInboxFilterOptions([session], [], 'task')).toEqual([
    { value: '123', count: 1 },
    { value: '456', count: 1 },
  ])
})

it('round trips quoted values containing spaces, commas, quotes, and field tokens', () => {
  const filters = [
    {
      key: 'project' as const,
      values: ['sample kind:review', 'service, worker', 'say "hello"'],
    },
    { key: 'kind' as const, values: ['Question'] },
  ]

  expect(parseInboxFilterQuery(formatInboxFilterQuery(filters))).toEqual(
    filters,
  )
})

it('counts each value after applying the other selected filters', () => {
  const filters = parseInboxFilterQuery('project:web-app kind:question,review')

  expect(getInboxFilterOptions(sessions, filters, 'kind')).toEqual([
    { value: 'Question', count: 1 },
    { value: 'Review', count: 1 },
  ])
})

it.each([
  { name: 'a typed prefix', query: 'kind:', cursor: 5, key: 'kind' },
  {
    name: 'the last of two conditions',
    query: 'project:web-app Task:#123',
    cursor: 25,
    key: 'task',
  },
  {
    name: 'an earlier condition',
    query: 'project:web-app kind:review',
    cursor: 10,
    key: 'project',
  },
  {
    name: 'a prefix inside quotes',
    query: 'project:"a kind:b"',
    cursor: 17,
    key: 'project',
  },
  { name: 'an unfinished prefix', query: 'kin', cursor: 3, key: undefined },
  {
    name: 'the start of the input',
    query: 'kind:review',
    cursor: 0,
    key: undefined,
  },
])('finds the field of $name at the cursor', ({ query, cursor, key }) => {
  expect(getInboxFilterKeyAt(query, cursor)).toEqual(key)
})
