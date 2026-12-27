import { expect, it } from 'vitest'

import {
  dismissAllReplyToasts,
  dismissReplyToast,
  emptyReplyToastState,
  observeReplyNotices,
  reconcileReplyToasts,
  type ReplyNotice,
  type ReplyNoticeSnapshot,
  type ReplyToastState,
  upsertReplyToast,
} from '#reply-notices'
import { isSession } from '#session-feed'
import type { Session, WaitingItem } from '#types'

const firstSince = '2030-01-01T10:00:00.000Z'
const laterSince = '2030-01-01T10:00:01.000Z'

type ReplySnapshotEntry = readonly [
  sessionId: string,
  replyIds: readonly string[],
  readAt?: string | null,
  turnItemReplyIds?: readonly string[],
]

function replySnapshot(
  entries: readonly ReplySnapshotEntry[],
): ReplyNoticeSnapshot {
  return new Map(
    entries.map(([sessionId, replyIds, readAt, turnItemReplyIds]) => [
      sessionId,
      {
        replyIds: new Set(replyIds),
        turnItemReplyIds: new Set(turnItemReplyIds ?? []),
        readAt: readAt == null ? null : Date.parse(readAt),
      },
    ]),
  )
}

function session(
  id: string,
  waitingItems: WaitingItem[] = [],
  overrides: Partial<Session> = {},
): Session {
  return {
    id,
    category: 'needs_action',
    isPaused: false,
    kind: null,
    title: 'Example session',
    preview: null,
    elapsedSeconds: 0,
    unread: false,
    task: null,
    repo: 'example-org/example-repo',
    project: 'example-project',
    parent: null,
    ancestorSessionIds: [],
    pullRequest: null,
    isToday: true,
    waitingItems,
    ...overrides,
  }
}

function question(seq: number, since = firstSince): WaitingItem {
  return { kind: 'Question', since, seq, title: `Question ${String(seq)}` }
}

function review(since = firstSince): WaitingItem {
  return { kind: 'Review', since, title: 'crit review' }
}

function error(since = firstSince): WaitingItem {
  return { kind: 'Error', since, title: 'Turn failed' }
}

function notice(
  sessionId: string,
  replyId = `inbox-item:${sessionId}`,
): ReplyNotice {
  return {
    replyId,
    sessionId,
    sessionTitle: 'Example session',
    kind: 'Question',
    iconKind: 'Question',
    detail: 'Example question',
    sortAt: Date.parse(firstSince),
  }
}

it('uses the first loaded session snapshot as a baseline', () => {
  const current = [session('sample-session', [question(1)])]

  expect(observeReplyNotices(null, current, null, true)).toEqual({
    snapshot: replySnapshot([
      ['sample-session', ['inbox-item:["sample-session","Question",1]:0']],
    ]),
    activeReplyIds: new Map([
      [
        'sample-session',
        new Set(['inbox-item:["sample-session","Question",1]:0']),
      ],
    ]),
    newNotices: [],
  })
})

it('uses the first snapshot after returning to the page as a baseline', () => {
  const previous = observeReplyNotices(
    null,
    [session('sample-session')],
    null,
  ).snapshot

  expect(
    observeReplyNotices(
      previous,
      [session('sample-session', [question(1)])],
      null,
      true,
    ),
  ).toEqual({
    snapshot: replySnapshot([
      ['sample-session', ['inbox-item:["sample-session","Question",1]:0']],
    ]),
    activeReplyIds: new Map([
      [
        'sample-session',
        new Set(['inbox-item:["sample-session","Question",1]:0']),
      ],
    ]),
    newNotices: [],
  })
})

it('does not notify an item that returns from Later', () => {
  const first = observeReplyNotices(
    null,
    [session('sample-session', [question(1)])],
    null,
  ).snapshot
  const later = observeReplyNotices(
    first,
    [session('sample-session', [question(1)], { category: 'later' })],
    null,
  ).snapshot

  expect(
    observeReplyNotices(
      later,
      [session('sample-session', [question(1)])],
      null,
    ),
  ).toEqual({
    snapshot: replySnapshot([
      [
        'sample-session',
        ['inbox-item:["sample-session","Question",1]:0'],
        undefined,
        ['inbox-item:["sample-session","Question",1]:0'],
      ],
    ]),
    activeReplyIds: new Map([
      [
        'sample-session',
        new Set(['inbox-item:["sample-session","Question",1]:0']),
      ],
    ]),
    newNotices: [],
  })
})

it('notifies a new starred inbox item with its item title', () => {
  const current = [session('sample-session', [question(1)])]
  const previous = replySnapshot([['sample-session', []]])

  expect(observeReplyNotices(previous, current, null)).toEqual({
    snapshot: replySnapshot([
      [
        'sample-session',
        ['inbox-item:["sample-session","Question",1]:0'],
        undefined,
        ['inbox-item:["sample-session","Question",1]:0'],
      ],
    ]),
    activeReplyIds: new Map([
      [
        'sample-session',
        new Set(['inbox-item:["sample-session","Question",1]:0']),
      ],
    ]),
    newNotices: [
      {
        replyId: 'inbox-item:["sample-session","Question",1]:0',
        sessionId: 'sample-session',
        sessionTitle: 'Example session',
        kind: 'Question',
        iconKind: 'Question',
        detail: 'Question 1',
        sortAt: Date.parse(firstSince),
      },
    ],
  })
})

it('does not notify again when an existing item gets a newer timestamp', () => {
  const previous = observeReplyNotices(
    null,
    [session('sample-session', [question(1)])],
    null,
  ).snapshot
  const current = [
    session('sample-session', [question(1, laterSince)], {
      updatedAt: '2030-01-01T10:00:02.000Z',
    }),
  ]

  expect(observeReplyNotices(previous, current, null)).toEqual({
    snapshot: replySnapshot([
      [
        'sample-session',
        ['inbox-item:["sample-session","Question",1]:0'],
        undefined,
        ['inbox-item:["sample-session","Question",1]:0'],
      ],
    ]),
    activeReplyIds: new Map([
      [
        'sample-session',
        new Set(['inbox-item:["sample-session","Question",1]:0']),
      ],
    ]),
    newNotices: [],
  })
})

it('does not notify an old reply when its session is starred later', () => {
  const previous = observeReplyNotices(
    null,
    [session('sample-session', [question(1)], { isToday: false })],
    null,
  ).snapshot

  expect(
    observeReplyNotices(
      previous,
      [session('sample-session', [question(1)])],
      null,
    ),
  ).toEqual({
    snapshot: replySnapshot([
      ['sample-session', ['inbox-item:["sample-session","Question",1]:0']],
    ]),
    activeReplyIds: new Map([
      [
        'sample-session',
        new Set(['inbox-item:["sample-session","Question",1]:0']),
      ],
    ]),
    newNotices: [],
  })
})

it('records a reply while its conversation is shown', () => {
  const previous = observeReplyNotices(
    null,
    [session('sample-session')],
    null,
  ).snapshot
  const current = [session('sample-session', [question(1)])]

  expect(observeReplyNotices(previous, current, 'sample-session')).toEqual({
    snapshot: replySnapshot([
      ['sample-session', ['inbox-item:["sample-session","Question",1]:0']],
    ]),
    activeReplyIds: new Map(),
    newNotices: [],
  })
})

it('does not notify a reply observed while its conversation was shown', () => {
  const previous = observeReplyNotices(
    null,
    [session('sample-session')],
    null,
  ).snapshot
  const current = [session('sample-session', [question(1)])]
  const shown = observeReplyNotices(previous, current, 'sample-session')

  expect(observeReplyNotices(shown.snapshot, current, null)).toEqual({
    snapshot: replySnapshot([
      ['sample-session', ['inbox-item:["sample-session","Question",1]:0']],
    ]),
    activeReplyIds: new Map([
      [
        'sample-session',
        new Set(['inbox-item:["sample-session","Question",1]:0']),
      ],
    ]),
    newNotices: [],
  })
})

it('only treats a turn as new when that session did not already have a turn', () => {
  const earlierTurn = session('sample-session', [], {
    category: 'done',
    unread: true,
    lastReplyLine: 'First reply line',
    updatedAt: firstSince,
  })
  const previous = observeReplyNotices(null, [earlierTurn], null).snapshot
  const updatedTurn = {
    ...earlierTurn,
    updatedAt: laterSince,
    lastReplyLine: 'Updated reply line',
  }

  expect(observeReplyNotices(previous, [updatedTurn], null)).toEqual({
    snapshot: replySnapshot([['sample-session', ['turn:sample-session']]]),
    activeReplyIds: new Map([
      ['sample-session', new Set(['turn:sample-session'])],
    ]),
    newNotices: [],
  })
})

it('uses the newest newly added item in each session', () => {
  const previous = observeReplyNotices(
    null,
    [session('sample-session', [question(1)])],
    null,
  ).snapshot
  const current = [
    session('sample-session', [
      question(1),
      question(2, '2030-01-01T10:00:02.000Z'),
      question(3, '2030-01-01T10:00:03.000Z'),
    ]),
  ]

  expect(observeReplyNotices(previous, current, null)).toEqual({
    snapshot: replySnapshot([
      [
        'sample-session',
        [
          'inbox-item:["sample-session","Question",1]:0',
          'inbox-item:["sample-session","Question",2]:0',
          'inbox-item:["sample-session","Question",3]:0',
        ],
        undefined,
        [
          'inbox-item:["sample-session","Question",1]:0',
          'inbox-item:["sample-session","Question",2]:0',
          'inbox-item:["sample-session","Question",3]:0',
        ],
      ],
    ]),
    activeReplyIds: new Map([
      [
        'sample-session',
        new Set([
          'inbox-item:["sample-session","Question",1]:0',
          'inbox-item:["sample-session","Question",2]:0',
          'inbox-item:["sample-session","Question",3]:0',
        ]),
      ],
    ]),
    newNotices: [
      {
        replyId: 'inbox-item:["sample-session","Question",3]:0',
        sessionId: 'sample-session',
        sessionTitle: 'Example session',
        kind: 'Question',
        iconKind: 'Question',
        detail: 'Question 3',
        sortAt: Date.parse('2030-01-01T10:00:03.000Z'),
      },
    ],
  })
})

it('notifies a Review created during an in-progress turn', () => {
  const waiting = {
    kind: 'Review',
    since: firstSince,
    title: 'Review draft',
    document: {
      id: 'review-document',
      kind: 'pr_draft',
      target: { title: 'Review draft' },
    },
  } satisfies WaitingItem
  const previous = observeReplyNotices(
    null,
    [session('review-session', [waiting], { category: 'in_progress' })],
    null,
  ).snapshot

  expect(
    observeReplyNotices(previous, [session('review-session', [waiting])], null)
      .newNotices,
  ).toEqual([
    {
      replyId: 'inbox-item:["review-session","Review","review-document"]:0',
      sessionId: 'review-session',
      sessionTitle: 'Example session',
      kind: 'Review',
      iconKind: 'Review',
      detail: 'Review draft',
      documentId: 'review-document',
      sortAt: Date.parse(firstSince),
    },
  ])
})

it('notifies a crit Review after its in-progress unlisted wait enters Inbox', () => {
  const critReview = review()
  const previous = observeReplyNotices(
    null,
    [
      session('crit-session', [], {
        category: 'in_progress',
        unlistedWaitingItems: [critReview],
      }),
    ],
    null,
  ).snapshot

  expect(
    observeReplyNotices(previous, [session('crit-session', [critReview])], null)
      .newNotices,
  ).toEqual([
    {
      replyId: 'inbox-item:["crit-session","Review",null]:0',
      sessionId: 'crit-session',
      sessionTitle: 'Example session',
      kind: 'Review',
      iconKind: 'Review',
      detail: 'crit review',
      sortAt: Date.parse(firstSince),
    },
  ])
})

it('notifies a Merge item that becomes ready during an in-progress turn', () => {
  const pendingPullRequest = {
    number: 18,
    state: 'Open',
    owner: 'example-org',
    repo: 'example-repo',
  } as const
  const previous = observeReplyNotices(
    null,
    [
      session('merge-session', [], {
        category: 'in_progress',
        pullRequests: [pendingPullRequest],
      }),
    ],
    null,
  ).snapshot

  expect(
    observeReplyNotices(
      previous,
      [
        session('merge-session', [], {
          pullRequests: [
            { ...pendingPullRequest, readyToMergeSince: laterSince },
          ],
        }),
      ],
      null,
    ).newNotices,
  ).toEqual([
    {
      replyId:
        'inbox-item:["merge-session","Merge","example-org","example-repo",18]:0',
      sessionId: 'merge-session',
      sessionTitle: 'Example session',
      kind: 'Merge',
      iconKind: 'Merge',
      detail: 'PR #18',
      sortAt: Date.parse(laterSince),
    },
  ])
})

it.each([
  { label: 'Error', item: error },
  { label: 'crit Review', item: review },
])('notifies a second $label with the same inbox key', ({ item }) => {
  const initial = observeReplyNotices(
    null,
    [session('repeat-session')],
    null,
  ).snapshot
  const first = observeReplyNotices(
    initial,
    [session('repeat-session', [item()])],
    null,
  ).snapshot
  const inProgress = observeReplyNotices(
    first,
    [session('repeat-session', [], { category: 'in_progress' })],
    null,
  ).snapshot

  expect(
    observeReplyNotices(
      inProgress,
      [session('repeat-session', [item(laterSince)])],
      null,
    ).newNotices,
  ).toEqual([
    {
      replyId: `inbox-item:["repeat-session","${item().kind}",null]:0`,
      sessionId: 'repeat-session',
      sessionTitle: 'Example session',
      kind: item().kind,
      iconKind: item().kind,
      detail: item(laterSince).title ?? null,
      sortAt: Date.parse(laterSince),
    },
  ])
})

it('returns the reply-only line without using the session preview', () => {
  const current = [
    session('sample-session', [], {
      category: 'done',
      unread: true,
      preview: 'A different waiting title',
      lastReplyLine: 'The reply starts here',
      updatedAt: laterSince,
    }),
  ]

  expect(
    observeReplyNotices(replySnapshot([['sample-session', []]]), current, null),
  ).toEqual({
    snapshot: replySnapshot([['sample-session', ['turn:sample-session']]]),
    activeReplyIds: new Map([
      ['sample-session', new Set(['turn:sample-session'])],
    ]),
    newNotices: [
      {
        replyId: 'turn:sample-session',
        sessionId: 'sample-session',
        sessionTitle: 'Example session',
        kind: 'Replied',
        iconKind: 'Replied',
        detail: 'The reply starts here',
        sortAt: Date.parse(laterSince),
      },
    ],
  })
})

it('notifies a reply-only turn while an already-read inbox item remains', () => {
  const previous = observeReplyNotices(
    null,
    [session('sample-session', [question(1)], { readAt: laterSince })],
    null,
  ).snapshot
  const current = [
    session('sample-session', [question(1)], {
      readAt: laterSince,
      unread: true,
      lastReplyLine: 'A reply arrived',
      updatedAt: laterSince,
    }),
  ]

  const observation = observeReplyNotices(previous, current, null)
  const repeated = observeReplyNotices(observation.snapshot, current, null)

  expect(observation.newNotices).toEqual([
    {
      replyId: 'turn:sample-session',
      sessionId: 'sample-session',
      sessionTitle: 'Example session',
      kind: 'Replied',
      iconKind: 'Replied',
      detail: 'A reply arrived',
      sortAt: Date.parse(laterSince),
    },
  ])
  expect(repeated.newNotices).toEqual([])
  expect(repeated.activeReplyIds).toEqual(
    new Map([['sample-session', new Set(['turn:sample-session'])]]),
  )
})

it('notifies a reply-only turn when an old Merge item remains', () => {
  const pendingPullRequest = {
    number: 18,
    state: 'Open',
    owner: 'example-org',
    repo: 'example-repo',
    readyToMergeSince: laterSince,
  } as const
  const beforeTurn = session('merge-session', [], {
    pullRequests: [pendingPullRequest],
    readAt: firstSince,
  })
  const baseline = observeReplyNotices(null, [beforeTurn], null, true).snapshot
  const inProgress = observeReplyNotices(
    baseline,
    [
      session('merge-session', [], {
        category: 'in_progress',
        pullRequests: [pendingPullRequest],
        readAt: firstSince,
      }),
    ],
    null,
  ).snapshot

  expect(
    observeReplyNotices(
      inProgress,
      [
        session('merge-session', [], {
          category: 'done',
          unread: true,
          pullRequests: [pendingPullRequest],
          readAt: firstSince,
          lastReplyLine: 'A later reply arrived',
          updatedAt: laterSince,
        }),
      ],
      null,
    ).newNotices,
  ).toEqual([
    {
      replyId: 'turn:merge-session',
      sessionId: 'merge-session',
      sessionTitle: 'Example session',
      kind: 'Replied',
      iconKind: 'Replied',
      detail: 'A later reply arrived',
      sortAt: Date.parse(laterSince),
    },
  ])
})

it('does not stack Replied after an item toast from the same working span', () => {
  const todo: WaitingItem = {
    kind: 'Todo',
    since: firstSince,
    requestedAt: laterSince,
    title: 'Add a test',
  }
  const baseline = observeReplyNotices(
    null,
    [session('todo-session', [], { readAt: firstSince })],
    null,
  ).snapshot
  const itemNotice = observeReplyNotices(
    baseline,
    [session('todo-session', [todo], { readAt: firstSince })],
    null,
  )
  const inProgress = observeReplyNotices(
    itemNotice.snapshot,
    [
      session('todo-session', [todo], {
        category: 'in_progress',
        readAt: firstSince,
      }),
    ],
    null,
  ).snapshot

  expect(
    observeReplyNotices(
      inProgress,
      [
        session('todo-session', [todo], {
          unread: true,
          readAt: firstSince,
          lastReplyLine: 'The turn ended',
          updatedAt: laterSince,
        }),
      ],
      null,
    ).newNotices,
  ).toEqual([])
})

it('does not notify Replied when the only change is that its old item disappeared', () => {
  const previous = observeReplyNotices(
    null,
    [session('sample-session', [question(1)], { unread: true })],
    null,
  ).snapshot

  expect(
    observeReplyNotices(
      previous,
      [session('sample-session', [], { category: 'done', unread: true })],
      null,
    ).newNotices,
  ).toEqual([])
})

it('does not stack Replied after a new item in the same turn', () => {
  const todo: WaitingItem = {
    kind: 'Todo',
    since: firstSince,
    requestedAt: laterSince,
    title: 'Add a test',
  }
  const previous = observeReplyNotices(
    null,
    [
      session('sample-session', [todo], {
        category: 'in_progress',
        readAt: firstSince,
      }),
    ],
    null,
  ).snapshot
  const current = session('sample-session', [todo], {
    readAt: firstSince,
    unread: true,
    updatedAt: laterSince,
  })
  const observation = observeReplyNotices(previous, [current], null)

  expect(observation.newNotices).toEqual([
    {
      replyId: 'inbox-item:["sample-session","Todo",null]:0',
      sessionId: 'sample-session',
      sessionTitle: 'Example session',
      kind: 'To-do',
      iconKind: 'Todo',
      detail: 'Add a test',
      sortAt: Date.parse(firstSince),
    },
  ])
  expect(
    observeReplyNotices(
      observation.snapshot,
      [{ ...current, readAt: null }],
      null,
    ).newNotices,
  ).toEqual([])
})

it('does not notify Replied when an item remains but readAt was never observed', () => {
  const existing = session('sample-session', [question(1)])
  const previous = observeReplyNotices(null, [existing], null).snapshot

  expect(
    observeReplyNotices(previous, [{ ...existing, unread: true }], null)
      .newNotices,
  ).toEqual([])
})

it('does not notify sessions without a star or sessions that ended', () => {
  const previous = replySnapshot([
    ['unstarred-session', []],
    ['ended-session', []],
  ])

  expect(
    observeReplyNotices(
      previous,
      [
        session('unstarred-session', [question(1)], { isToday: false }),
        session('unstarred-turn', [], {
          category: 'done',
          unread: true,
          isToday: false,
        }),
        session('ended-session', [question(1)], { isEnded: true }),
        session('interrupted-session', [], {
          category: 'waiting',
          isPaused: true,
          unread: false,
          readAt: laterSince,
        }),
      ],
      null,
    ),
  ).toEqual({
    snapshot: replySnapshot([
      [
        'unstarred-session',
        ['inbox-item:["unstarred-session","Question",1]:0'],
      ],
      ['unstarred-turn', ['turn:unstarred-turn']],
      ['ended-session', []],
      ['interrupted-session', [], laterSince],
    ]),
    activeReplyIds: new Map(),
    newNotices: [],
  })
})

it.each([
  {
    label: 'answered elsewhere',
    current: session('sample-session'),
    shownSessionId: null,
  },
  {
    label: 'unstarred',
    current: session('sample-session', [question(1)], { isToday: false }),
    shownSessionId: null,
  },
  {
    label: 'ended',
    current: session('sample-session', [question(1)], { isEnded: true }),
    shownSessionId: null,
  },
  {
    label: 'shown',
    current: session('sample-session', [question(1)]),
    shownSessionId: 'sample-session',
  },
  {
    label: 'shown reply-only turn',
    current: session('sample-session', [], {
      category: 'done',
      unread: true,
    }),
    shownSessionId: 'sample-session',
  },
])(
  'removes a toast when its reply is $label',
  ({ current, shownSessionId }) => {
    const state: ReplyToastState = {
      entries: [
        {
          notice: notice(
            'sample-session',
            'inbox-item:["sample-session","Question",1]:0',
          ),
        },
      ],
      grouped: false,
    }
    const observation = observeReplyNotices(
      replySnapshot([
        ['sample-session', ['inbox-item:["sample-session","Question",1]:0']],
      ]),
      [current],
      shownSessionId,
    )

    expect(reconcileReplyToasts(state, observation.activeReplyIds)).toEqual(
      emptyReplyToastState,
    )
  },
)

it('groups the third overlapping session in newest-first order', () => {
  const first = notice('first-session')
  const second = notice('second-session')
  const third = notice('third-session')
  const grouped = [first, second, third].reduce(
    (state, current) => upsertReplyToast(state, current),
    emptyReplyToastState,
  )

  expect(grouped).toEqual({
    entries: [{ notice: third }, { notice: second }, { notice: first }],
    grouped: true,
  })
})

it('refreshes a replaced row and keeps grouped mode after rows are removed', () => {
  const first = notice('first-session')
  const second = notice('second-session')
  const third = notice('third-session')
  const replacement = {
    ...notice('second-session', 'inbox-item:second-session-new'),
    kind: 'Review',
  }
  const grouped = [first, second, third].reduce(
    (state, current) => upsertReplyToast(state, current),
    emptyReplyToastState,
  )
  const refreshed = upsertReplyToast(grouped, replacement)
  const afterDismiss = dismissReplyToast(refreshed, 'third-session')

  expect(afterDismiss).toEqual({
    entries: [{ notice: replacement }, { notice: first }],
    grouped: true,
  })
})

it('removes only inactive rows from a grouped reply toast', () => {
  const first = notice('first-session')
  const second = notice('second-session')
  const third = notice('third-session')
  const grouped = [first, second, third].reduce(
    (state, current) => upsertReplyToast(state, current),
    emptyReplyToastState,
  )

  expect(
    reconcileReplyToasts(
      grouped,
      new Map([
        ['first-session', new Set([first.replyId])],
        ['second-session', new Set<string>()],
        ['third-session', new Set([third.replyId])],
      ]),
    ),
  ).toEqual({
    entries: [{ notice: third }, { notice: first }],
    grouped: true,
  })
})

it('resets grouped mode after every row is removed', () => {
  const grouped = [
    notice('first-session'),
    notice('second-session'),
    notice('third-session'),
  ].reduce(
    (state, current) => upsertReplyToast(state, current),
    emptyReplyToastState,
  )

  expect(
    dismissReplyToast(
      dismissReplyToast(
        dismissReplyToast(grouped, 'first-session'),
        'second-session',
      ),
      'third-session',
    ),
  ).toEqual(emptyReplyToastState)
})

it('dismisses all rows in the grouped reply toast', () => {
  const grouped = [
    notice('first-session'),
    notice('second-session'),
    notice('third-session'),
  ].reduce(
    (state, current) => upsertReplyToast(state, current),
    emptyReplyToastState,
  )

  expect(dismissAllReplyToasts(grouped)).toEqual(emptyReplyToastState)
})

it.each([
  {
    label: 'a string reply line',
    session: session('sample-session', [], {
      lastReplyLine: 'Example reply',
    }),
    expected: true,
  },
  {
    label: 'a reply line with the wrong type',
    session: { ...session('sample-session'), lastReplyLine: 42 },
    expected: false,
  },
])('validates $label in the session feed', ({ session: current, expected }) => {
  expect(isSession(current)).toEqual(expected)
})
