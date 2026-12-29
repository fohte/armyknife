import { expect, it } from 'vitest'

import {
  groupInboxItems,
  inboxItemTitle,
  inboxItemWaitingSince,
  listInboxItems,
  sessionKnownInboxItemKeys,
  sessionUnopenedReplies,
  unopenedStarredReplySessionIds,
} from '#inbox-items'
import type { InboxSort } from '#inbox-sort'
import type { PullRequest, Session, WaitingItem } from '#types'

const since = '2030-01-01T10:00:00.000Z'

function session(
  id: string,
  waitingItems: WaitingItem[],
  overrides: Partial<Session> = {},
): Session {
  return {
    id,
    category: 'needs_action',
    isPaused: false,
    kind: null,
    title: 'Rework the retry policy',
    preview: null,
    elapsedSeconds: 0,
    unread: false,
    task: null,
    repo: 'sample-org/service',
    project: 'service',
    parent: null,
    ancestorSessionIds: [],
    pullRequest: null,
    waitingItems,
    ...overrides,
  }
}

function onlyItem(waiting: WaitingItem, overrides: Partial<Session> = {}) {
  const [item] = listInboxItems([session('sample', [waiting], overrides)])
  if (item === undefined) throw new Error('Expected an Inbox item')
  return item
}

it('lists the items of needs action sessions except Stopped', () => {
  const question: WaitingItem = { kind: 'Question', since }
  const todo: WaitingItem = { kind: 'Todo', since, seq: 3 }
  const stopped: WaitingItem = { kind: 'Stopped', since }
  const withoutItems = session('sample-without-items', [])
  delete withoutItems.waitingItems
  const first = session('sample-first', [question, stopped, todo])
  const second = session('sample-second', [question])

  expect(
    listInboxItems([
      first,
      withoutItems,
      session('sample-stopped', [stopped]),
      session('sample-ended', [question], { isEnded: true }),
      session('sample-later', [question], { category: 'later' }),
      session('sample-done', [question], { category: 'done' }),
      second,
    ]),
  ).toEqual([
    {
      key: '["sample-first","Question",null]:0',
      session: first,
      waiting: question,
    },
    { key: '["sample-first","Todo",3]:0', session: first, waiting: todo },
    {
      key: '["sample-second","Question",null]:0',
      session: second,
      waiting: question,
    },
  ])
})

it('returns only inbox items newer than readAt', () => {
  const old: WaitingItem = {
    kind: 'Question',
    since: '2030-01-01T09:59:59.000Z',
  }
  const newer: WaitingItem = {
    kind: 'Approve',
    since: '2030-01-01T10:00:01.000Z',
    requestId: 'new',
  }
  const owner = session('sample', [old, newer], {
    readAt: '2030-01-01T10:00:00.000Z',
  })

  expect(sessionUnopenedReplies(owner)).toEqual([
    {
      type: 'inbox-item',
      item: {
        key: '["sample","Approve","new"]:0',
        session: owner,
        waiting: newer,
      },
    },
  ])
})

const unreadAction = session('unread-action', [], { unread: true })
const pausedDone = session('paused-done', [], {
  category: 'done',
  isPaused: true,
})
const waitingUnread = session('waiting-unread', [], {
  category: 'waiting',
  unread: true,
})
const readPaused = session('read-paused', [], {
  category: 'done',
  isPaused: true,
  readAt: '2030-01-01T10:00:00.000Z',
})

it.each([
  {
    name: 'an unread needs action turn',
    owner: unreadAction,
    expected: [{ type: 'turn', session: unreadAction }],
  },
  {
    name: 'a paused done turn without readAt',
    owner: pausedDone,
    expected: [{ type: 'turn', session: pausedDone }],
  },
  { name: 'a waiting turn', owner: waitingUnread, expected: [] },
  { name: 'a paused turn that was read', owner: readPaused, expected: [] },
])('returns unopened replies for $name', ({ owner, expected }) => {
  expect(sessionUnopenedReplies(owner)).toEqual(expected)
})

it('keeps future-dated inbox items unopened after readAt', () => {
  const owner = session('future-item', [], {
    category: 'waiting',
    pullRequests: [
      { ...pullRequest, readyToMergeSince: '2035-01-01T00:00:00.000Z' },
    ],
    readAt: '2030-01-01T10:00:00.000Z',
  })

  expect(sessionUnopenedReplies(owner)).toEqual([
    {
      type: 'inbox-item',
      item: {
        key: '["future-item","Merge","sample-org","service",12]',
        session: owner,
        waiting: {
          kind: 'Merge',
          since: '2035-01-01T00:00:00.000Z',
          title: 'PR #12 Limit the retries',
        },
        pullRequest: {
          ...pullRequest,
          readyToMergeSince: '2035-01-01T00:00:00.000Z',
        },
      },
    },
  ])
})

it('uses a permission request time after readAt even when since is older', () => {
  const waiting: WaitingItem = {
    kind: 'Plan',
    since: '2030-01-01T09:59:00.000Z',
    requestedAt: '2030-01-01T10:02:00.000Z',
    requestId: 'sample-request',
  }
  const owner = session('permission-after-read', [waiting], {
    readAt: '2030-01-01T10:01:00.000Z',
  })

  expect(sessionUnopenedReplies(owner)).toEqual([
    {
      type: 'inbox-item',
      item: {
        key: '["permission-after-read","Plan","sample-request"]:0',
        session: owner,
        waiting,
      },
    },
  ])
})

it('does not treat an older permission request as unopened when since is newer', () => {
  const waiting: WaitingItem = {
    kind: 'Approve',
    since: '2030-01-01T10:02:00.000Z',
    requestedAt: '2030-01-01T09:59:00.000Z',
    requestId: 'sample-request',
  }
  const owner = session('permission-before-read', [waiting], {
    readAt: '2030-01-01T10:01:00.000Z',
  })

  expect(sessionUnopenedReplies(owner)).toEqual([])
})

it('marks unopened replies only for other starred sessions', () => {
  const waiting: WaitingItem = { kind: 'Question', since }
  const opened = session('opened', [waiting], { isToday: true })
  const starredReply = session('starred-reply', [waiting], { isToday: true })
  const readStarred = session('read-starred', [waiting], {
    isToday: true,
    readAt: '2030-01-01T10:00:01.000Z',
  })
  const unstarredReply = session('unstarred-reply', [waiting])
  const mergeOnly = session('merge-only', [], {
    category: 'waiting',
    isToday: true,
    readAt: since,
    pullRequests: [
      { ...pullRequest, readyToMergeSince: '2030-01-01T10:00:01.000Z' },
    ],
  })
  const starredTurn = session('starred-turn', [], {
    category: 'done',
    isToday: true,
    unread: true,
  })

  expect(
    unopenedStarredReplySessionIds(
      [
        opened,
        starredReply,
        readStarred,
        unstarredReply,
        mergeOnly,
        starredTurn,
      ],
      opened,
    ),
  ).toEqual(new Set(['starred-reply', 'merge-only', 'starred-turn']))
})

it('gives every item its own key', () => {
  const approve: WaitingItem = { kind: 'Approve', since, tool: 'Bash' }
  const owner = session('sample', [
    { kind: 'Todo', since, seq: 1 },
    { kind: 'Todo', since, seq: 2 },
    { ...approve, requestId: 'sample-request' },
    approve,
    approve,
    {
      kind: 'Review',
      since,
      document: { id: 'sample-draft', kind: 'pr_draft', target: {} },
    },
  ])

  expect(listInboxItems([owner])).toEqual([
    {
      key: '["sample","Todo",1]:0',
      session: owner,
      waiting: owner.waitingItems?.[0],
    },
    {
      key: '["sample","Todo",2]:0',
      session: owner,
      waiting: owner.waitingItems?.[1],
    },
    {
      key: '["sample","Approve","sample-request"]:0',
      session: owner,
      waiting: owner.waitingItems?.[2],
    },
    {
      key: '["sample","Approve",null]:0',
      session: owner,
      waiting: owner.waitingItems?.[3],
    },
    {
      key: '["sample","Approve",null]:1',
      session: owner,
      waiting: owner.waitingItems?.[4],
    },
    {
      key: '["sample","Review","sample-draft"]:0',
      session: owner,
      waiting: owner.waitingItems?.[5],
    },
  ])
})

it('keeps an item the same object while its session does', () => {
  const listed = session('sample', [{ kind: 'Question', since }])
  const [before] = listInboxItems([listed])
  const [after] = listInboxItems([listed])

  expect(before === after).toEqual(true)
})

it('reuses known inbox item keys for the same session object', () => {
  const original = session('sample', [{ kind: 'Todo', since, seq: 1 }])
  const updated = {
    ...original,
    waitingItems: [{ kind: 'Todo' as const, since, seq: 2 }],
  }
  const first = sessionKnownInboxItemKeys(original)
  const repeated = sessionKnownInboxItemKeys(original)
  const next = sessionKnownInboxItemKeys(updated)

  const getActual = () => ({
    first,
    sameSessionReference: repeated === first,
    next,
    updatedSessionReference: next !== first,
  })

  expect(getActual()).toEqual({
    first: ['["sample","Todo",1]:0'],
    sameSessionReference: true,
    next: ['["sample","Todo",2]:0'],
    updatedSessionReference: true,
  })
})

it.each<{
  name: string
  waiting: Omit<WaitingItem, 'since'>
  preview?: string
  expected: string
}>([
  {
    name: 'the title of the item',
    waiting: { kind: 'Todo', title: 'Check the staging page' },
    preview: 'The change is ready.',
    expected: 'Check the staging page',
  },
  {
    name: 'the tool to approve',
    waiting: { kind: 'Approve', tool: 'Bash' },
    preview: 'The change is ready.',
    expected: 'Run Bash',
  },
  {
    name: 'an approval of an unknown tool',
    waiting: { kind: 'Approve' },
    expected: 'Run a tool',
  },
  {
    name: 'the first line of the preview',
    waiting: { kind: 'Question' },
    preview: '  Which limit should it use?\r\nThe default is 3.',
    expected: 'Which limit should it use?',
  },
  {
    name: 'the session title without a preview',
    waiting: { kind: 'Error' },
    expected: 'Rework the retry policy',
  },
  {
    name: 'the session title when the preview starts with an empty line',
    waiting: { kind: 'Question' },
    preview: '\nThe default is 3.',
    expected: 'Rework the retry policy',
  },
])('titles an item with $name', ({ waiting, preview = null, expected }) => {
  expect(inboxItemTitle(onlyItem({ ...waiting, since }, { preview }))).toEqual(
    expected,
  )
})

const pullRequest: PullRequest = {
  number: 12,
  state: 'Open',
  owner: 'sample-org',
  repo: 'service',
  title: 'Limit the retries',
}

it.each<{
  name: string
  document?: WaitingItem['document']
  overrides?: Partial<Session>
  expected: string
}>([
  {
    name: 'crit without a pull request',
    expected: 'Review in crit',
  },
  {
    name: 'crit of a pull request',
    overrides: { pullRequest },
    expected: 'PR #12 Limit the retries',
  },
  {
    name: 'crit of a pull request whose title is unknown',
    overrides: { pullRequest: { number: 12, state: 'Open' } },
    expected: 'PR #12',
  },
  {
    name: 'replies on a pull request of the session',
    document: {
      id: 'sample-replies',
      kind: 'review_replies',
      target: { repository: 'sample-org/service', pullRequestNumber: 12 },
    },
    overrides: {
      pullRequests: [
        { ...pullRequest, repo: 'worker', title: 'Rename the worker' },
        pullRequest,
      ],
    },
    expected: 'PR #12 Limit the retries',
  },
  {
    name: 'replies on a pull request the session does not have',
    document: {
      id: 'sample-replies',
      kind: 'review_replies',
      target: { repository: 'sample-org/worker', pullRequestNumber: 12 },
    },
    overrides: { pullRequest },
    expected: 'Review replies PR #12',
  },
  {
    name: 'replies without a pull request number',
    document: { id: 'sample-replies', kind: 'review_replies', target: {} },
    expected: 'Review replies',
  },
  {
    name: 'a titled pull request draft',
    document: {
      id: 'sample-draft',
      kind: 'pr_draft',
      target: { title: 'Limit the retries', branch: 'sample/limit-retries' },
    },
    overrides: { pullRequest },
    expected: 'Limit the retries',
  },
  {
    name: 'a pull request draft without a title',
    document: {
      id: 'sample-draft',
      kind: 'pr_draft',
      target: { title: '', branch: 'sample/limit-retries' },
    },
    expected: 'PR draft sample/limit-retries',
  },
  {
    name: 'an issue comment',
    document: {
      id: 'sample-comment',
      kind: 'issue_comment',
      target: { repository: 'sample-org/service', issueNumber: 34 },
    },
    expected: 'Issue comment #34',
  },
])('titles the review of $name', ({ document, overrides, expected }) => {
  const waiting: WaitingItem = {
    kind: 'Review',
    since,
    ...(document === undefined ? {} : { document }),
  }

  expect(inboxItemTitle(onlyItem(waiting, overrides))).toEqual(expected)
})

it.each<{ name: string; occurredAt?: string; expected: string }>([
  { name: 'the item without a wait result', expected: since },
  {
    name: 'a wait that ended after the item appeared',
    occurredAt: '2030-01-01T11:00:00.000Z',
    expected: '2030-01-01T11:00:00.000Z',
  },
  {
    name: 'an item newer than the end of the wait',
    occurredAt: '2030-01-01T09:00:00.000Z',
    expected: since,
  },
  {
    name: 'an item whose wait result has an invalid time',
    occurredAt: 'unknown',
    expected: since,
  },
])('counts the age from $name', ({ occurredAt, expected }) => {
  const item = onlyItem(
    { kind: 'Question', since },
    occurredAt === undefined
      ? {}
      : {
          untilDoneResult: {
            outcome: 'resumed',
            taskId: 'sample-wait',
            targets: [],
            occurredAt,
          },
        },
  )

  expect(inboxItemWaitingSince(item)).toEqual(Date.parse(expected))
})

it.each<{ sort: InboxSort; expected: { name: string; titles: string[] }[] }>([
  {
    sort: 'updated',
    expected: [
      { name: 'Starred', titles: ['starred 13:00', 'starred 09:00'] },
      {
        name: 'Others',
        titles: ['zeta low 14:00', 'alpha 12:00', 'zeta high 11:00'],
      },
    ],
  },
  {
    // The rank tq gives a priority decides, not its number.
    sort: 'priority',
    expected: [
      { name: 'Starred', titles: ['starred 13:00', 'starred 09:00'] },
      {
        name: 'Others',
        titles: ['zeta high 11:00', 'zeta low 14:00', 'alpha 12:00'],
      },
    ],
  },
  {
    sort: 'project',
    expected: [
      { name: 'Starred', titles: ['starred 13:00', 'starred 09:00'] },
      {
        name: 'Others',
        titles: ['alpha 12:00', 'zeta high 11:00', 'zeta low 14:00'],
      },
    ],
  },
])('groups the items and sorts them by $sort', ({ sort, expected }) => {
  const todo = (name: string, time: string): WaitingItem => ({
    kind: 'Todo',
    title: `${name} ${time}`,
    since: `2030-01-01T${time}:00.000Z`,
  })
  const task = (priority: number | null) => ({
    id: 'sample-task',
    number: 1,
    title: 'Sample task',
    priority,
    priorityOrder: priority === 2 ? 0 : 1,
  })
  const items = listInboxItems([
    session('sample-zeta-high', [todo('zeta high', '11:00')], {
      project: 'zeta',
      task: task(2),
    }),
    session('sample-alpha', [todo('alpha', '12:00')], {
      project: 'alpha',
      task: task(1),
    }),
    session('sample-zeta-low', [todo('zeta low', '14:00')], {
      project: 'zeta',
      task: task(1),
    }),
    session(
      'sample-starred',
      [todo('starred', '09:00'), todo('starred', '13:00')],
      { isToday: true },
    ),
  ])

  expect(
    groupInboxItems(items, sort).map((group) => ({
      name: group.name,
      titles: group.items.map(inboxItemTitle),
    })),
  ).toEqual(expected)
})

it('keeps the given order of items that wait since the same time', () => {
  const items = listInboxItems([
    session('sample-first', [{ kind: 'Question', since }]),
    session('sample-second', [{ kind: 'Question', since }]),
  ])

  expect(groupInboxItems(items, 'updated')).toEqual([{ name: 'Others', items }])
})

const mergeablePullRequest: PullRequest = {
  ...pullRequest,
  readyToMergeSince: since,
}

const untilDoneWait = { waiting: true, targets: [] }

it.each<{ name: string; overrides: Partial<Session>; listed: boolean }>([
  { name: 'a needs action session', overrides: {}, listed: true },
  {
    name: 'a waiting session',
    overrides: { category: 'waiting' },
    listed: true,
  },
  { name: 'a finished session', overrides: { category: 'done' }, listed: true },
  {
    name: 'a session in Later until done',
    overrides: { category: 'later', untilDone: untilDoneWait },
    listed: true,
  },
  {
    name: 'a session the user put in Later',
    overrides: {
      category: 'later',
      untilDone: { waiting: false, targets: [] },
    },
    listed: false,
  },
  {
    name: 'a working session',
    overrides: { category: 'in_progress' },
    listed: false,
  },
  { name: 'an ended session', overrides: { isEnded: true }, listed: false },
  {
    name: 'a session whose pull request is not ready to merge',
    overrides: { pullRequests: [pullRequest] },
    listed: false,
  },
])(
  'decides whether to list the pull request of $name',
  ({ overrides, listed }) => {
    const owner = session('sample', [], {
      pullRequests: [mergeablePullRequest],
      ...overrides,
    })

    expect(listInboxItems([owner])).toEqual(
      listed
        ? [
            {
              key: '["sample","Merge","sample-org","service",12]',
              session: owner,
              pullRequest: mergeablePullRequest,
              waiting: {
                kind: 'Merge',
                since,
                title: 'PR #12 Limit the retries',
              },
            },
          ]
        : [],
    )
  },
)

it('lists a pull request to merge besides the other items of the session', () => {
  const owner = session('sample', [{ kind: 'Question', since }], {
    pullRequests: [
      mergeablePullRequest,
      { ...mergeablePullRequest, number: 13, title: 'Log the retries' },
    ],
  })

  expect(listInboxItems([owner]).map(inboxItemTitle)).toEqual([
    'Rework the retry policy',
    'PR #12 Limit the retries',
    'PR #13 Log the retries',
  ])
})

it('counts the age of a pull request to merge without the wait result', () => {
  const [item] = listInboxItems([
    session('sample', [], {
      pullRequests: [mergeablePullRequest],
      untilDoneResult: {
        outcome: 'resumed',
        taskId: 'sample-wait',
        targets: [],
        occurredAt: '2030-01-01T11:00:00.000Z',
      },
    }),
  ])

  expect(item && inboxItemWaitingSince(item)).toEqual(Date.parse(since))
})

it('sorts by tq priority across the categories of the sessions', () => {
  const task = (priorityOrder?: number) => ({
    id: 'sample-task',
    number: 1,
    title: 'Sample task',
    priority: 1,
    ...(priorityOrder === undefined ? {} : { priorityOrder }),
  })
  const todo = (title: string): WaitingItem => ({ kind: 'Todo', title, since })
  const merge = (title: string): PullRequest => ({
    ...mergeablePullRequest,
    title,
  })
  // In the server order, which is by category first.
  const items = listInboxItems([
    session('sample-taskless', [todo('no task')]),
    session('sample-low', [todo('low')], { task: task(1) }),
    session('sample-waiting', [], {
      category: 'waiting',
      task: task(0),
      pullRequests: [merge('high')],
    }),
    session('sample-done', [], {
      category: 'done',
      task: task(),
      pullRequests: [merge('unranked')],
    }),
  ])

  expect(
    groupInboxItems(items, 'priority').map((group) => ({
      name: group.name,
      titles: group.items.map(inboxItemTitle),
    })),
  ).toEqual([
    {
      name: 'Others',
      titles: ['PR #12 high', 'low', 'PR #12 unranked', 'no task'],
    },
  ])
})
