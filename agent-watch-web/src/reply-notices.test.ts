import { expect, it } from 'vitest'

import {
  dismissAllReplyToasts,
  dismissReplyToast,
  emptyReplyToastState,
  observeReplyNotices,
  reconcileReplyToasts,
  type ReplyNotice,
  type ReplyToastState,
  upsertReplyToast,
} from '#reply-notices'
import { isSession } from '#session-feed'
import type { Session, WaitingItem } from '#types'

const firstSince = '2030-01-01T10:00:00.000Z'
const laterSince = '2030-01-01T10:00:01.000Z'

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
    snapshot: new Map([
      [
        'sample-session',
        new Set(['inbox-item:["sample-session","Question",1]:0']),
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
    snapshot: new Map([
      [
        'sample-session',
        new Set(['inbox-item:["sample-session","Question",1]:0']),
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

it('does not notify an item that returns from Later', () => {
  const first = observeReplyNotices(
    null,
    [session('sample-session', [question(1)])],
    null,
  ).snapshot
  const later = observeReplyNotices(
    first,
    [session('sample-session', [], { category: 'later' })],
    null,
  ).snapshot

  expect(
    observeReplyNotices(
      later,
      [session('sample-session', [question(1)])],
      null,
    ),
  ).toEqual({
    snapshot: new Map([
      [
        'sample-session',
        new Set(['inbox-item:["sample-session","Question",1]:0']),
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
  const previous = new Map([['sample-session', new Set<string>()]])

  expect(observeReplyNotices(previous, current, null)).toEqual({
    snapshot: new Map([
      [
        'sample-session',
        new Set(['inbox-item:["sample-session","Question",1]:0']),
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
    snapshot: new Map([
      [
        'sample-session',
        new Set(['inbox-item:["sample-session","Question",1]:0']),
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
    snapshot: new Map([
      [
        'sample-session',
        new Set(['inbox-item:["sample-session","Question",1]:0']),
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

it('records a reply while its conversation is shown', () => {
  const previous = observeReplyNotices(
    null,
    [session('sample-session')],
    null,
  ).snapshot
  const current = [session('sample-session', [question(1)])]

  expect(observeReplyNotices(previous, current, 'sample-session')).toEqual({
    snapshot: new Map([
      [
        'sample-session',
        new Set(['inbox-item:["sample-session","Question",1]:0']),
      ],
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
    snapshot: new Map([
      [
        'sample-session',
        new Set(['inbox-item:["sample-session","Question",1]:0']),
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
    snapshot: new Map([['sample-session', new Set(['turn:sample-session'])]]),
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
    snapshot: new Map([
      [
        'sample-session',
        new Set([
          'inbox-item:["sample-session","Question",1]:0',
          'inbox-item:["sample-session","Question",2]:0',
          'inbox-item:["sample-session","Question",3]:0',
        ]),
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
    observeReplyNotices(
      new Map([['sample-session', new Set()]]),
      current,
      null,
    ),
  ).toEqual({
    snapshot: new Map([['sample-session', new Set(['turn:sample-session'])]]),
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

it('does not notify sessions without a star or sessions that ended', () => {
  const previous = new Map([
    ['unstarred-session', new Set<string>()],
    ['ended-session', new Set<string>()],
  ])

  expect(
    observeReplyNotices(
      previous,
      [
        session('unstarred-session', [question(1)], { isToday: false }),
        session('ended-session', [question(1)], { isEnded: true }),
        session('interrupted-session', [], {
          category: 'waiting',
          isPaused: true,
          unread: true,
        }),
      ],
      null,
    ),
  ).toEqual({
    snapshot: new Map([
      [
        'unstarred-session',
        new Set(['inbox-item:["unstarred-session","Question",1]:0']),
      ],
      ['ended-session', new Set()],
      ['interrupted-session', new Set()],
    ]),
    activeReplyIds: new Map([['interrupted-session', new Set()]]),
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
      new Map([
        [
          'sample-session',
          new Set(['inbox-item:["sample-session","Question",1]:0']),
        ],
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
