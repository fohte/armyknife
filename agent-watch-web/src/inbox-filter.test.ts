import { expect, it } from 'vitest'

import {
  filterInboxItems,
  filterInboxSessions,
  formatInboxFilterQuery,
  getInboxFilterKeyAt,
  getInboxFilterOptions,
  parseInboxFilterQuery,
} from '#inbox-filter'
import { listInboxItems } from '#inbox-items'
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
    waitingItems: [{ kind: 'Question', since: '2030-01-01T10:00:00.000Z' }],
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

it('counts the items of each value after applying the other selected filters', () => {
  const filters = parseInboxFilterQuery('project:web-app kind:question,review')

  expect(getInboxFilterOptions(sessions, filters, 'kind')).toEqual([
    { value: 'Question', count: 1 },
    { value: 'Review', count: 0 },
  ])
})

const sessionWithItems: Session = {
  id: 'sample-items',
  category: 'needs_action',
  isPaused: false,
  kind: 'Stopped',
  title: 'Rework the retry policy',
  preview: null,
  elapsedSeconds: 5,
  unread: false,
  task: null,
  repo: 'sample-org/worker',
  project: 'api',
  parent: null,
  ancestorSessionIds: [],
  pullRequest: null,
  waitingItems: [
    {
      kind: 'Todo',
      title: 'Check the page',
      since: '2030-01-01T10:00:00.000Z',
    },
    { kind: 'Todo', title: 'Run the job', since: '2030-01-01T11:00:00.000Z' },
    {
      kind: 'Review',
      title: 'Read the draft',
      since: '2030-01-01T12:00:00.000Z',
    },
    { kind: 'Stopped', since: '2030-01-01T13:00:00.000Z' },
  ],
}

it.each([
  { query: 'kind:todo', expected: ['Check the page', 'Run the job'] },
  { query: 'kind:to-do', expected: ['Check the page', 'Run the job'] },
  { query: 'kind:To-do', expected: ['Check the page', 'Run the job'] },
  { query: 'kind:review', expected: ['Read the draft'] },
  { query: 'kind:stopped', expected: [] },
  {
    query: 'project:api',
    expected: ['Check the page', 'Run the job', 'Read the draft'],
  },
  { query: 'project:web-app kind:todo', expected: [] },
])('judges each item of a session by $query', ({ query, expected }) => {
  const filters = parseInboxFilterQuery(query)
  const result = () => ({
    items: filterInboxItems(listInboxItems([sessionWithItems]), filters).map(
      ({ waiting }) => waiting.title,
    ),
    sessions: filterInboxSessions([sessionWithItems], filters),
  })

  expect(result()).toEqual({
    items: expected,
    sessions: expected.length === 0 ? [] : [sessionWithItems],
  })
})

it('keeps one kind condition for both spellings of To-do', () => {
  expect(parseInboxFilterQuery('kind:to-do,todo')).toEqual([
    { key: 'kind', values: ['to-do'] },
  ])
})

it('offers the kinds the Inbox lists, without Stopped', () => {
  const stoppedLater: Session = {
    ...sessionWithItems,
    id: 'sample-stopped-later',
    category: 'later',
  }

  expect(
    getInboxFilterOptions(
      [...sessions, sessionWithItems, stoppedLater],
      [],
      'kind',
    ),
  ).toEqual([
    { value: 'Error', count: 0 },
    { value: 'Question', count: 1 },
    { value: 'Review', count: 1 },
    { value: 'To-do', count: 2 },
  ])
})

it('counts items for a field other than the kind', () => {
  expect(
    getInboxFilterOptions([...sessions, sessionWithItems], [], 'repo'),
  ).toEqual([
    { value: 'sample-org/service', count: 1 },
    { value: 'sample-org/worker', count: 3 },
  ])
})

function withPullRequestToMerge(
  id: string,
  category: Session['category'],
): Session {
  return {
    ...sessionWithItems,
    id,
    category,
    kind: 'Review',
    waitingItems: [],
    untilDone: { waiting: true, targets: [] },
    pullRequests: [
      {
        number: 12,
        state: 'Open',
        owner: 'sample-org',
        repo: 'worker',
        title: 'Limit the retries',
        readyToMergeSince: '2030-01-01T10:00:00.000Z',
      },
    ],
  }
}

function filteredIds(owners: Session[], query: string) {
  const filters = parseInboxFilterQuery(query)

  return {
    items: filterInboxItems(listInboxItems(owners), filters).map(
      ({ session }) => session.id,
    ),
    sessions: filterInboxSessions(owners, filters).map(({ id }) => id),
  }
}

it.each([
  {
    query: 'kind:merge',
    expected: { items: ['sample-later-pr', 'sample-done-pr'], sessions: [] },
  },
  {
    query: 'kind:review',
    expected: { items: [], sessions: ['sample-later-pr', 'sample-done-pr'] },
  },
])(
  'filters Later and Done rows by $query as if they had no pull request to merge',
  ({ query, expected }) => {
    const owners = [
      withPullRequestToMerge('sample-later-pr', 'later'),
      withPullRequestToMerge('sample-done-pr', 'done'),
    ]

    expect(filteredIds(owners, query)).toEqual(expected)
  },
)

it('offers Merge as a kind and counts the pull requests to merge', () => {
  expect(
    getInboxFilterOptions(
      [withPullRequestToMerge('sample-waiting-pr', 'waiting')],
      [],
      'kind',
    ),
  ).toEqual([{ value: 'Merge', count: 1 }])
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
