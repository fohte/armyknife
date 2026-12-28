import { expect, it } from 'vitest'

import { replyNoticeTabRequest } from '#reply-notice-navigation'
import type { ReplyNotice } from '#reply-notices'
import type { Session } from '#types'

function notice(overrides: Partial<ReplyNotice> = {}): ReplyNotice {
  return {
    replyId: 'inbox-item:example-session',
    sessionId: 'example-session',
    sessionTitle: 'Example session',
    kind: 'Review',
    iconKind: 'Review',
    detail: 'Review the example draft',
    sortAt: 1_800_000_000_000,
    ...overrides,
  }
}

function session(overrides: Partial<Session> = {}): Session {
  return {
    id: 'example-session',
    category: 'needs_action',
    isPaused: false,
    kind: 'Review',
    title: 'Example session',
    preview: null,
    elapsedSeconds: 0,
    unread: true,
    task: null,
    repo: 'example-org/example-repo',
    project: 'example-project',
    parent: null,
    ancestorSessionIds: [],
    pullRequest: null,
    ...overrides,
  }
}

it.each([
  {
    label: 'an open review document',
    notice: notice({ documentId: 'example-document' }),
    session: session({ reviewDocumentIds: ['example-document'] }),
    expected: {
      sessionId: 'example-session',
      tabId: 'review-document',
      documentId: 'example-document',
    },
  },
  {
    label: 'a review document that has closed',
    notice: notice({ documentId: 'example-document' }),
    session: session({ reviewDocumentIds: [] }),
    expected: { sessionId: 'example-session', tabId: 'conversation' },
  },
  {
    label: 'an available crit tab',
    notice: notice(),
    session: session({
      webUis: [{ name: 'crit', url: 'https://example.test/review' }],
    }),
    expected: { sessionId: 'example-session', tabId: 'crit' },
  },
  {
    label: 'a pending crit tab',
    notice: notice(),
    session: session({
      isWaitingForCritReview: true,
      critUrl: 'https://example.test/review',
    }),
    expected: { sessionId: 'example-session', tabId: 'crit' },
  },
  {
    label: 'a crit tab that has closed',
    notice: notice(),
    session: session({ isWaitingForCritReview: false, critUrl: null }),
    expected: { sessionId: 'example-session', tabId: 'conversation' },
  },
  {
    label: 'a non-review reply',
    notice: notice({ kind: 'Question', iconKind: 'Question' }),
    session: session(),
    expected: { sessionId: 'example-session', tabId: 'conversation' },
  },
])(
  'opens $label in its available view',
  ({ notice: reply, session: owner, expected }) => {
    expect(replyNoticeTabRequest(reply, owner)).toEqual(expected)
  },
)

it('opens the conversation when the session has disappeared', () => {
  expect(
    replyNoticeTabRequest(
      notice({ documentId: 'example-document' }),
      undefined,
    ),
  ).toEqual({
    sessionId: 'example-session',
    tabId: 'conversation',
  })
})
