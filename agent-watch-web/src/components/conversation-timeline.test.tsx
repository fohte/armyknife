import { act } from 'react'
import { createRoot, type Root } from 'react-dom/client'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'

import type { AsyncAction } from '#async-action-feedback'
import { ConversationTimeline } from '#components/conversation-timeline'

let container: HTMLDivElement
let root: Root | null = null

beforeEach(() => {
  vi.stubGlobal('IS_REACT_ACT_ENVIRONMENT', true)
  container = document.createElement('div')
  document.body.append(container)
  root = createRoot(container)
})

afterEach(() => {
  if (root !== null) act(() => root?.unmount())
  root = null
  container.remove()
  vi.unstubAllGlobals()
})

type MessageFixture = { label: string; timestamp?: string }

const first = { label: 'First', timestamp: '2034-03-19T10:00:00Z' }
const second = { label: 'Second', timestamp: '2034-03-19T10:10:00+00:00' }
const card = { label: 'Card' }

function at(time: string) {
  return Date.parse(`2034-03-19T${time}:00Z`)
}

function action(
  id: number,
  createdAt: number,
  overrides: Partial<AsyncAction> = {},
): AsyncAction {
  return {
    id,
    sessionId: 'parent-session',
    sessionTitle: 'Review the sample change',
    kind: 'merge',
    status: 'merged',
    pullRequestNumber: id,
    createdAt,
    ...overrides,
  }
}

function renderRows({
  actions,
  messages = [],
  newerMessages = [],
  gapCount = 0,
  hasOlderMessages = false,
  loading = false,
}: {
  actions: readonly AsyncAction[]
  messages?: readonly MessageFixture[]
  newerMessages?: readonly MessageFixture[]
  gapCount?: number
  hasOlderMessages?: boolean
  loading?: boolean
}) {
  const gapStart = 100
  const toRows = (fixtures: readonly MessageFixture[], start: number) =>
    fixtures.map(({ label, timestamp }, offset) => ({
      index: start + offset,
      timestamp,
      element: <div key={label}>{label}</div>,
    }))
  act(() => {
    root?.render(
      <ConversationTimeline
        actions={actions}
        hasActiveTool={false}
        hasOlderMessages={hasOlderMessages}
        loading={loading}
        loadingOlder={false}
        messageCount={messages.length}
        messages={toRows(messages, 0)}
        newerMessages={toRows(newerMessages, gapStart)}
        gapCount={gapCount}
        gapStart={gapStart}
        onLoadOlder={() => undefined}
        onScroll={() => undefined}
        scrollRef={null}
        sessionId="parent-session"
        sessionTitle="Review the sample change"
      />,
    )
  })
  return Array.from(
    container.querySelector('.conversation-scroll')?.children ?? [],
    (element) => element.textContent,
  )
}

const mixedRows = [
  first,
  card,
  { label: 'Unreadable', timestamp: 'unknown' },
  second,
]

it.each([
  {
    name: 'before the first later message, below untimed rows',
    createdAt: at('10:05'),
    expected: ['First', 'Card', 'Unreadable', 'Merged PR #1', 'Second'],
  },
  {
    name: 'before a message recorded at the same time',
    createdAt: at('10:10'),
    expected: ['First', 'Card', 'Unreadable', 'Merged PR #1', 'Second'],
  },
  {
    name: 'at the end when no message is as late',
    createdAt: at('10:20'),
    expected: ['First', 'Card', 'Unreadable', 'Second', 'Merged PR #1'],
  },
  {
    name: 'at the top when it predates the whole conversation',
    createdAt: at('09:00'),
    expected: ['Merged PR #1', 'First', 'Card', 'Unreadable', 'Second'],
  },
  {
    name: 'before a later message while a card stays at the end',
    createdAt: at('10:05'),
    messages: [first, second, card],
    expected: ['First', 'Merged PR #1', 'Second', 'Card'],
  },
])('places a result $name', ({ createdAt, messages = mixedRows, expected }) => {
  expect(renderRows({ actions: [action(1, createdAt)], messages })).toEqual([
    'Start of session',
    ...expected,
  ])
})

it.each([
  {
    name: 'marks the start above the first message once nothing older is left',
    messages: [first],
    hasOlderMessages: false,
    loading: false,
    expected: ['Start of session', 'First'],
  },
  {
    name: 'leaves the start unmarked while older messages remain',
    messages: [first],
    hasOlderMessages: true,
    loading: false,
    expected: ['Load older messages', 'First'],
  },
  {
    name: 'leaves the start unmarked while the conversation loads',
    messages: [first],
    hasOlderMessages: false,
    loading: true,
    expected: ['First'],
  },
  {
    name: 'leaves the start unmarked without messages',
    messages: [],
    hasOlderMessages: false,
    loading: false,
    expected: ['No messages yet.'],
  },
])('$name', ({ expected, ...props }) => {
  expect(renderRows({ actions: [], ...props })).toEqual(expected)
})

it.each([
  {
    name: 'waits for the older page it belongs to',
    createdAt: at('09:00'),
    hasOlderMessages: true,
    expected: ['Load older messages', 'Card', 'First'],
  },
  {
    name: 'goes above every row once nothing older is left',
    createdAt: at('09:00'),
    hasOlderMessages: false,
    expected: ['Start of session', 'Merged PR #1', 'Card', 'First'],
  },
  {
    name: 'shows when it is as old as the oldest timed message',
    createdAt: at('10:00'),
    hasOlderMessages: true,
    expected: ['Load older messages', 'Card', 'Merged PR #1', 'First'],
  },
])('$name', ({ createdAt, hasOlderMessages, expected }) => {
  expect(
    renderRows({
      actions: [action(1, createdAt)],
      messages: [card, first],
      hasOlderMessages,
    }),
  ).toEqual(expected)
})

it('orders results by position time, then start time, then id', () => {
  expect(
    renderRows({
      actions: [
        action(3, at('10:30'), { positionedAt: at('10:10') }),
        action(2, at('10:05')),
        action(1, at('10:05')),
      ],
      messages: [first, second],
    }),
  ).toEqual([
    'Start of session',
    'First',
    'Merged PR #1',
    'Merged PR #2',
    'Merged PR #3',
    'Second',
  ])
})

it('places a result from the unloaded gap after the gap marker', () => {
  expect(
    renderRows({
      actions: [action(1, at('10:05'))],
      messages: [first],
      newerMessages: [second],
      gapCount: 4,
    }),
  ).toEqual([
    'Start of session',
    'First',
    '4 messages not loaded · they load when you scroll here',
    'Merged PR #1',
    'Second',
  ])
})

it('leaves out until-done results and results of other sessions', () => {
  expect(
    renderRows({
      actions: [
        action(1, at('10:05'), {
          kind: 'until_done',
          status: 'untilDoneResumed',
        }),
        action(2, at('10:05'), { sessionId: 'another-session' }),
      ],
      messages: [first],
    }),
  ).toEqual(['Start of session', 'First'])
})

it.each([
  {
    kind: 'close' as const,
    status: 'closed' as const,
    expected: 'Closed session · 10:21',
  },
  {
    kind: 'discard' as const,
    status: 'closed' as const,
    expected: 'Closed session and deleted worktree · 10:21',
  },
  {
    kind: 'work_type' as const,
    status: 'workTypeSet' as const,
    expected: 'Work type updated',
  },
  {
    kind: 'undelivered_message' as const,
    status: 'undeliveredMessageActionFailed' as const,
    expected: 'Undelivered message action failed',
  },
])('labels a $kind result as $expected', ({ kind, status, expected }) => {
  expect(
    renderRows({
      actions: [
        action(1, new Date(2034, 2, 19, 10, 20).getTime(), {
          kind,
          status,
          retryable: false,
          completedAt: new Date(2034, 2, 19, 10, 21).getTime(),
        }),
      ],
    }),
  ).toEqual(['No messages yet.', expected])
})

it.each<{ name: string; overrides: Partial<AsyncAction>; expected: string[] }>([
  {
    name: 'keeps the line of a running command',
    overrides: { status: 'runningCommand' },
    expected: ['First', 'Running command… · 10:05'],
  },
  {
    name: 'leaves out a command that succeeded',
    overrides: { status: 'ranCommand' },
    expected: ['First'],
  },
  {
    name: 'leaves out a command that failed with a result',
    overrides: { status: 'commandFailed', exitCode: 1 },
    expected: ['First'],
  },
  {
    name: 'leaves out a command that was cancelled',
    overrides: { status: 'cancelledCommand' },
    expected: ['First'],
  },
  {
    name: 'keeps the line of a command without a result',
    overrides: {
      status: 'commandFailed',
      error: 'session has ended',
      retryable: false,
    },
    expected: ['First', 'Command failedsession has ended · 10:05'],
  },
  {
    name: 'keeps the line of a cancelled command whose result is not delivered',
    overrides: { status: 'cancelledCommand', undelivered: true },
    expected: ['First', 'Cancelled command · 10:05'],
  },
])('$name', ({ overrides, expected }) => {
  const createdAt = new Date(2034, 2, 19, 10, 5).getTime()

  expect(
    renderRows({
      actions: [action(1, createdAt, { kind: 'command', ...overrides })],
      messages: [{ label: 'First' }],
    }),
  ).toEqual(['Start of session', ...expected])
})
