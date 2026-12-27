import '#layers.css'

import { act } from 'react'
import { createRoot, type Root } from 'react-dom/client'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { userEvent } from 'vitest/browser'

import { App } from '#App'
import type { ReferencedCard } from '#referenced-items'
import type {
  ChatItem,
  Session,
  SessionsResponse,
  SettledPermission,
} from '#types'

const capturedFeed = vi.hoisted(() => ({
  onSessions: null as
    | ((
        response: unknown,
        changedSessionIds: readonly string[],
        changedSessions: readonly Session[],
        removedSessionIds: readonly string[],
      ) => void)
    | null,
}))

vi.mock('#components/use-session-work-type', async () => {
  const { createEmptySessionWorkType } =
    await import('#components/use-session-work-type-fixtures.test')
  return { useSessionWorkType: createEmptySessionWorkType }
})

vi.mock('#session-feed', async (importOriginal) => ({
  ...(await importOriginal<typeof import('#session-feed')>()),
  startSessionFeed: (
    onSessions: NonNullable<typeof capturedFeed.onSessions>,
  ) => {
    capturedFeed.onSessions = onSessions
    return () => {
      capturedFeed.onSessions = null
    }
  },
}))

let container: HTMLDivElement
let root: Root
let revision = 0
// How the server answers an operation; a test replaces it to delay or fail one.
let respondToOperation: (path: string) => Promise<Response>
let operations: { path: string; body: unknown }[]
// What the next conversation read returns.
let cardSeqs: readonly number[]
// The session's own cards other than the to-dos of `cardSeqs`.
let otherCards: readonly ChatItem[]
// What a lookup of proposals and to-dos finds.
let cardRecords: readonly ReferencedCard[]
// Whether the web can approve and reject permission requests.
let offersPermission: boolean
let chatMessages: readonly ChatItem[]
let settledPermissions: readonly SettledPermission[]
let replyText: string

const nativeMatchMedia = window.matchMedia.bind(window)

// The test viewport is as narrow as a phone's.
function desktopMatchMedia(media: string) {
  const query = nativeMatchMedia(media)
  Object.defineProperty(query, 'matches', {
    configurable: true,
    get: () => false,
  })
  return query
}

// Each to-do is one item, and its title names its session.
function session(
  id: string,
  todos: readonly number[],
  category: Session['category'] = 'needs_action',
): Session {
  return {
    id,
    category,
    isPaused: false,
    kind: category === 'needs_action' ? 'Todo' : null,
    title: `Session ${id}`,
    preview: null,
    elapsedSeconds: 8,
    unread: false,
    task: null,
    repo: 'example/service',
    project: 'sample project',
    parent: null,
    ancestorSessionIds: [],
    pullRequest: null,
    waitingItems: todos.map((seq) => ({
      kind: 'Todo',
      since: '2020-01-01T00:00:00.000Z',
      seq,
      title: `Check ${id} ${String(seq)}`,
    })),
  }
}

function askingSession(requestId?: string): Session {
  return {
    ...session('a', []),
    kind: 'Question',
    waitingItems: [
      {
        kind: 'Question',
        since: '2020-01-01T00:00:00.000Z',
        title: 'Which sample region?',
        ...(requestId === undefined ? {} : { requestId }),
      },
    ],
  }
}

function askedQuestion(
  requestId?: string,
  answer: string | null = null,
): Extract<ChatItem, { type: 'question' }> {
  return {
    type: 'question',
    ...(requestId === undefined ? {} : { requestId }),
    questions: [
      {
        question: 'Which sample region?',
        choices: [{ label: 'East' }, { label: 'West' }],
        multi_select: false,
        answer,
      },
    ],
  }
}

function waitingFor(
  waiting: Omit<NonNullable<Session['waitingItems']>[number], 'since'>,
): Session {
  return {
    ...session('a', []),
    kind: waiting.kind,
    waitingItems: [{ since: '2020-01-01T00:00:00.000Z', ...waiting }],
  }
}

function reviewSession(document: boolean): Session {
  const since = '2020-01-01T00:00:00.000Z'
  return {
    ...session('a', []),
    kind: 'Review',
    ...(document
      ? { reviewDocumentIds: ['sample-draft'] }
      : {
          isWaitingForCritReview: true,
          critUrl: 'http://127.0.0.1:5000/review/sample',
        }),
    waitingItems: [
      {
        kind: 'Review',
        since,
        ...(document
          ? {
              document: {
                id: 'sample-draft',
                kind: 'draft' as const,
                target: {},
              },
            }
          : {}),
      },
    ],
  }
}

// A session in Later until done, whose pull request may be ready to merge.
function mergeSession(
  readyToMerge = true,
  overrides: Partial<NonNullable<Session['pullRequests']>[number]> = {},
): Session {
  return {
    ...session('m', [], 'later'),
    untilDone: { waiting: true, targets: [] },
    pullRequests: [
      {
        number: 12,
        state: 'Open',
        owner: 'example',
        repo: 'service',
        title: 'Limit the retries',
        headSha: 'sample-head',
        ciState: 'Successful',
        ...(readyToMerge
          ? { readyToMergeSince: '2020-01-01T00:00:00.000Z' }
          : {}),
        ...overrides,
      },
    ],
  }
}

const readRequest = (sessionId: string) => ({
  path: `/api/sessions/${sessionId}/read`,
  body: null,
})

function json(body: unknown) {
  return new Response(JSON.stringify(body), {
    headers: { 'Content-Type': 'application/json' },
  })
}

function failure() {
  return Promise.resolve(
    new Response(JSON.stringify({ error: 'Sample failure' }), { status: 500 }),
  )
}

function conversation(sessionId: string) {
  return {
    messages: [...chatMessages, { type: 'assistant', text: replyText }],
    pendingDescendantCards: [
      ...cardSeqs.map((seq) => ({
        type: 'todo',
        seq,
        title: `Check ${sessionId} ${String(seq)}`,
        detail: null,
        completed: false,
        resolution: null,
        comment: null,
        createdAt: '2020-01-01T00:00:00.000Z',
      })),
      ...otherCards,
    ].map((item) => ({
      sessionId,
      sessionTitle: `Session ${sessionId}`,
      own: true,
      item,
    })),
    backgroundTasks: [],
    settledPermissions,
    start: 0,
    total: chatMessages.length + 1,
    hasUnansweredProposal: false,
    activeQuestionIndex: null,
  }
}

const fetchMock: typeof fetch = (input, init) => {
  const url = new URL(
    input instanceof Request ? input.url : input,
    'http://localhost',
  )
  const [, , , sessionId = '', resource] = url.pathname.split('/')
  if (url.pathname === '/api/references') {
    return Promise.resolve(json({ cards: { found: cardRecords, failed: [] } }))
  }
  if (init?.method === 'POST') {
    operations.push({
      path: url.pathname,
      body:
        typeof init.body === 'string'
          ? (JSON.parse(init.body) as unknown)
          : null,
    })
    return respondToOperation(url.pathname)
  }
  if (resource === 'messages') {
    return Promise.resolve(json(conversation(sessionId)))
  }
  if (resource === 'actions') {
    return Promise.resolve(
      json({
        message: true,
        answerQuestion: true,
        ...(offersPermission
          ? { permission: { approve: true, reject: true } }
          : {}),
        interrupt: false,
        openInTerminal: false,
        rewind: false,
      }),
    )
  }
  return new Promise<Response>(() => undefined)
}

// Answers the reads of one review document, and leaves the rest to `fallback`.
function reviewDraftFetch(
  summary: { kind: string; target: object },
  content: { frontmatter: object; body: string },
  fallback: typeof fetch = fetchMock,
): typeof fetch {
  return (input, init) => {
    const { pathname } = new URL(
      input instanceof Request ? input.url : input,
      'http://localhost',
    )
    if (pathname.endsWith('/review-documents')) {
      return Promise.resolve(
        json([
          { id: 'sample-draft', canSave: true, canFinish: true, ...summary },
        ]),
      )
    }
    if (pathname.endsWith('/review-documents/sample-draft')) {
      return Promise.resolve(
        json({ id: 'sample-draft', revision: 'sample-revision', ...content }),
      )
    }
    return fallback(input, init)
  }
}

async function settle() {
  await act(async () => {
    for (let index = 0; index < 3; index += 1) {
      await new Promise<void>((resolve) => window.setTimeout(resolve, 0))
    }
  })
}

async function publish(sessions: Session[]) {
  const onSessions = capturedFeed.onSessions
  if (onSessions === null) throw new Error('The session feed has not started')
  revision += 1
  const response: SessionsResponse = { revision, sessions }
  const ids = sessions.map(({ id }) => id)
  act(() => {
    onSessions(response, ids, sessions, [])
  })
  await settle()
}

async function render(sessions: Session[]) {
  act(() => {
    root.render(<App />)
  })
  await publish(sessions)
}

function text(selector: string) {
  return container.querySelector(selector)?.textContent ?? null
}

function element(selector: string) {
  const found = container.querySelector<HTMLElement>(selector)
  if (found === null) throw new Error(`Element not found: ${selector}`)
  return found
}

function readScreen() {
  return {
    item: text('.inbox-item-pane h2'),
    position: text(
      '.inbox-item-pane-header > span:not(.inbox-item-pane-moves)',
    ),
    selectedRow: text(
      '[data-session-row][aria-current="true"] .inbox-item-title',
    ),
    empty: text('.inbox-empty-message'),
    conversation: text('.conversation-pane h1'),
  }
}

function screenAndOperations() {
  return { screen: readScreen(), operations }
}

function itemScreen(item: string, position: string | null) {
  return {
    item,
    position,
    selectedRow: position === null ? null : item,
    empty: null,
    conversation: null,
  }
}

// A settled item keeps its row, without a place in the list.
function settledScreen(item: string) {
  return { ...itemScreen(item, null), selectedRow: item }
}

function conversationScreen(conversation: string) {
  return {
    item: null,
    position: null,
    selectedRow: null,
    empty: null,
    conversation,
  }
}

function readFailure() {
  return {
    ...readScreen(),
    error: text('.inbox-item-pane-footer .conversation-error[role="alert"]'),
    reply: replyBox().value,
  }
}

function readMergeItem() {
  return {
    ...readScreen(),
    kind: text('.inbox-item-pane-kind'),
    hasCard:
      container.querySelector(
        '.inbox-item-pane-card, .inbox-item-pane .pending-card-body',
      ) !== null,
    reply: text('.inbox-item-pane-reply p'),
    laterExpanded: element('.later-collapsed-row').getAttribute(
      'aria-expanded',
    ),
  }
}

function mergeItem(position: string | null) {
  return {
    ...itemScreen('PR #12 Limit the retries', position),
    kind: 'Merge',
    hasCard: false,
    reply: 'First reply',
    laterExpanded: 'false',
  }
}

// Whether each highlighted row is of an item or of a whole session.
function selectedRows() {
  return Array.from(
    container.querySelectorAll('[data-session-row][aria-current="true"]'),
    (row) =>
      row.querySelector('.inbox-item-title') === null ? 'session' : 'item',
  )
}

function readSides() {
  return {
    conversation: text('.conversation-pane h1'),
    selected: selectedRows(),
  }
}

async function clickElement(target: HTMLElement) {
  act(() => {
    target.click()
  })
  await settle()
}

function button(label: string) {
  const found = Array.from(container.querySelectorAll('button')).find(
    (candidate) => candidate.textContent === label,
  )
  if (found === undefined) throw new Error(`Button not found: ${label}`)
  return found
}

async function click(label: string) {
  await clickElement(button(label))
}

async function clickRow(kind: 'item' | 'session') {
  const row = Array.from(
    container.querySelectorAll<HTMLButtonElement>('[data-session-row]'),
  ).find(
    (candidate) =>
      (candidate.querySelector('.inbox-item-title') === null) ===
      (kind === 'session'),
  )
  if (row === undefined) throw new Error(`Row not found: ${kind}`)
  await clickElement(row)
}

async function press(key: string, target: EventTarget = window) {
  act(() => {
    target.dispatchEvent(
      new KeyboardEvent('keydown', { key, bubbles: true, cancelable: true }),
    )
  })
  await settle()
}

function replyBox() {
  const textarea = container.querySelector<HTMLTextAreaElement>(
    '.inbox-item-pane textarea[aria-label="Message"]',
  )
  if (textarea === null) throw new Error('Reply box not found')
  return textarea
}

async function fillReply(value: string) {
  await act(async () => {
    await userEvent.fill(replyBox(), value)
  })
}

beforeEach(() => {
  vi.stubGlobal('IS_REACT_ACT_ENVIRONMENT', true)
  vi.stubGlobal('fetch', fetchMock)
  vi.stubGlobal('matchMedia', desktopMatchMedia)
  respondToOperation = () =>
    Promise.resolve(new Response(null, { status: 204 }))
  operations = []
  cardSeqs = [1, 2]
  otherCards = []
  cardRecords = []
  offersPermission = false
  chatMessages = []
  settledPermissions = []
  replyText = 'First reply'
  window.history.replaceState(null, '', '/')
  window.localStorage.clear()
  container = document.createElement('div')
  document.body.append(container)
  root = createRoot(container)
})

afterEach(() => {
  act(() => {
    root.unmount()
  })
  container.remove()
  vi.unstubAllGlobals()
})

it('does not mark a session read while only its Inbox item is shown', async () => {
  await render([session('a', [1])])

  expect(screenAndOperations()).toEqual({
    screen: itemScreen('Check a 1', '1 of 1'),
    operations: [],
  })
})

it('opens the first item and moves to the next one once the answered item leaves', async () => {
  await render([session('a', [1]), session('b', [1])])
  const first = readScreen()
  await click('Mark done')
  const answered = readScreen()
  await publish([session('a', [], 'in_progress'), session('b', [1])])

  expect(first).toEqual(itemScreen('Check a 1', '1 of 2'))
  expect(answered).toEqual(itemScreen('Check a 1', '1 of 2'))
  expect(readScreen()).toEqual(itemScreen('Check b 1', '1 of 1'))
})

it('leaves a settled item without waiting for the answer to it', async () => {
  respondToOperation = () => new Promise(() => undefined)
  await render([session('a', [1]), session('b', [1])])
  await click('Mark done')
  await publish([session('a', [], 'in_progress'), session('b', [1])])

  expect(readScreen()).toEqual(itemScreen('Check b 1', '1 of 1'))
})

it.each([
  {
    name: 'a to-do done while its session still waits',
    before: session('a', [1, 2]),
    after: session('a', [2]),
    next: itemScreen('Check a 2', '1 of 2'),
  },
  {
    name: 'a question answered while its session resumed',
    before: askingSession('sample-request'),
    after: session('a', [], 'in_progress'),
    next: itemScreen('Check b 1', '1 of 1'),
  },
  {
    name: 'a review finished while its session resumed',
    before: reviewSession(false),
    after: session('a', [], 'in_progress'),
    next: itemScreen('Check b 1', '1 of 1'),
  },
  {
    name: 'a proposal answered elsewhere',
    before: waitingFor({ kind: 'Proposal', seq: 1, title: 'Pick a sample' }),
    after: session('a', [], 'in_progress'),
    next: itemScreen('Check b 1', '1 of 1'),
  },
  {
    name: 'a permission approved elsewhere',
    before: waitingFor({
      kind: 'Approve',
      requestId: 'sample-request',
      tool: 'Bash',
    }),
    after: session('a', [], 'in_progress'),
    next: itemScreen('Check b 1', '1 of 1'),
  },
])('opens the next item after $name', async ({ before, after, next }) => {
  await render([before, session('b', [1])])
  await publish([after, session('b', [1])])

  expect(readScreen()).toEqual(next)
})

it.each([
  {
    name: 'a review still waiting while its session resumed',
    before: reviewSession(false),
    title: 'crit のレビュー',
  },
  {
    name: 'a to-do folded while it is open',
    before: session('a', [1]),
    title: 'Check a 1',
  },
])('keeps $name until it is settled', async ({ before, title }) => {
  await render([before, session('b', [1])])
  await publish([
    {
      ...session('a', [], 'in_progress'),
      unlistedWaitingItems: before.waitingItems ?? [],
    },
    session('b', [1]),
  ])
  const unlisted = readScreen()
  await publish([session('a', [], 'in_progress'), session('b', [1])])

  const screens = () => ({ unlisted, settled: readScreen() })
  expect(screens()).toEqual({
    unlisted: itemScreen(title, null),
    settled: itemScreen('Check b 1', '1 of 1'),
  })
})

it('waits for the answer to succeed before leaving an item put off elsewhere', async () => {
  let succeed: () => void = () => undefined
  respondToOperation = () =>
    new Promise((resolve) => {
      succeed = () => {
        resolve(new Response(null, { status: 204 }))
      }
    })
  await render([session('a', [1]), session('b', [1])])
  await click('Mark done')
  await publish([session('a', [1], 'later'), session('b', [1])])
  const sending = readScreen()
  succeed()
  await settle()

  const screens = () => ({ sending, sent: readScreen() })
  expect(screens()).toEqual({
    sending: itemScreen('Check a 1', null),
    sent: itemScreen('Check b 1', '1 of 1'),
  })
})

it.each([
  {
    name: 'that left the list',
    after: [session('a', [1], 'in_progress'), session('b', [1])],
    position: null,
  },
  {
    name: 'still listed',
    after: [session('a', [1]), session('b', [1])],
    position: '1 of 2',
  },
])(
  'keeps the failure and the typed reply of an item $name',
  async ({ after, position }) => {
    respondToOperation = failure
    await render([session('a', [1]), session('b', [1])])
    await fillReply('Retry the sample job')
    await click('Mark done')
    await publish(after)

    const expected = {
      ...itemScreen('Check a 1', position),
      error: 'Sample failure',
      reply: 'Retry the sample job',
    }
    expect(readFailure()).toEqual(expected)
  },
)

it('does not carry a failure over to another item of the session', async () => {
  respondToOperation = failure
  await render([session('a', [1, 2])])
  await click('Mark done')
  const failed = readFailure()
  await press('j')

  const expectedFailed = {
    ...itemScreen('Check a 1', '1 of 2'),
    error: 'Sample failure',
    reply: '',
  }
  const expectedOther = {
    ...itemScreen('Check a 2', '2 of 2'),
    error: null,
    reply: '',
  }
  expect(failed).toEqual(expectedFailed)
  expect(readFailure()).toEqual(expectedOther)
})

it('keeps an item that left the list unsettled until moving on from it', async () => {
  await render([session('a', [1]), session('b', [1])])
  await publish([session('a', [1], 'in_progress'), session('b', [1])])
  const left = readScreen()
  await press('j')

  expect(left).toEqual(itemScreen('Check a 1', null))
  expect(readScreen()).toEqual(itemScreen('Check b 1', '1 of 1'))
})

it('moves on when the session leaves the list', async () => {
  await render([session('a', [1]), session('b', [1])])
  await publish([session('b', [1])])

  expect(readScreen()).toEqual(itemScreen('Check b 1', '1 of 1'))
})

it.each([
  {
    name: 'a button that takes the focus',
    press: (button: HTMLElement) => {
      button.focus()
    },
  },
  // As in WebKit, where only the pointer reaches the button.
  {
    name: 'a button that takes no focus',
    press: (button: HTMLElement) => {
      button.dispatchEvent(new PointerEvent('pointerdown', { bubbles: true }))
    },
  },
])(
  'moves the focus to the next title after $name of the item',
  async ({ press: pressButton }) => {
    let succeed: () => void = () => undefined
    respondToOperation = () =>
      new Promise((resolve) => {
        succeed = () => {
          resolve(new Response(null, { status: 204 }))
        }
      })
    await render([session('a', [1]), session('b', [1])])
    const button = Array.from(container.querySelectorAll('button')).find(
      (candidate) => candidate.textContent === 'Mark done',
    )
    act(() => {
      if (button !== undefined) pressButton(button)
    })
    await click('Mark done')
    await publish([session('a', [], 'in_progress'), session('b', [1])])
    succeed()
    await settle()

    const actual = () => ({
      ...readScreen(),
      titleFocused: document.activeElement === element('.inbox-item-pane h2'),
    })
    expect(actual()).toEqual({
      ...itemScreen('Check b 1', '1 of 1'),
      titleFocused: true,
    })
  },
)

it('leaves the focus outside the item where it is when moving on', async () => {
  await render([session('a', [1]), session('b', [1])])
  await click('Mark done')
  const outside = element('.later-collapsed-row')
  act(() => {
    outside.focus()
  })
  await publish([session('a', [], 'in_progress'), session('b', [1])])

  const actual = () => ({
    ...readScreen(),
    outsideFocused: document.activeElement === outside,
  })
  expect(actual()).toEqual({
    ...itemScreen('Check b 1', '1 of 1'),
    outsideFocused: true,
  })
})

const cardComment = '.inbox-item-pane .pending-card-body textarea'

async function focus(selector: string) {
  act(() => {
    element(selector).focus()
  })
  await settle()
}

async function blur() {
  act(() => {
    if (document.activeElement instanceof HTMLElement) {
      document.activeElement.blur()
    }
  })
  await settle()
}

it.each([
  {
    name: 'the reply box',
    waiting: session('a', [1]),
    title: 'Check a 1',
    field: '.inbox-item-pane textarea[aria-label="Message"]',
  },
  {
    name: 'the comment of a card',
    waiting: session('a', [1]),
    title: 'Check a 1',
    field: cardComment,
  },
  {
    name: 'the free answer',
    waiting: askingSession('sample-request'),
    title: 'Which sample region?',
    field: '.inbox-item-pane .chat-question-composer textarea',
  },
])(
  'leaves a settled item only once $name loses the focus',
  async ({ waiting, title, field }) => {
    if (waiting.kind === 'Question') {
      cardSeqs = []
      chatMessages = [askedQuestion('sample-request')]
    }
    await render([waiting, session('b', [1])])
    await focus(field)
    await publish([session('a', [], 'in_progress'), session('b', [1])])
    const typing = readScreen()
    await blur()

    const screens = () => ({ typing, left: readScreen() })
    expect(screens()).toEqual({
      typing: settledScreen(title),
      left: itemScreen('Check b 1', '1 of 1'),
    })
  },
)

it('keeps a settled item while the focus moves to another of its fields', async () => {
  await render([session('a', [1]), session('b', [1])])
  await focus('.inbox-item-pane textarea[aria-label="Message"]')
  await publish([session('a', [], 'in_progress'), session('b', [1])])
  await focus(cardComment)

  expect(readScreen()).toEqual(settledScreen('Check a 1'))
})

// A press as the pointer makes it, which moves the focus before the click.
async function pointerClick(label: string) {
  // Outside `act`, which would hold back rendering until the click ends.
  vi.stubGlobal('IS_REACT_ACT_ENVIRONMENT', false)
  await userEvent.click(button(label), { delay: 50 })
  vi.stubGlobal('IS_REACT_ACT_ENVIRONMENT', true)
  await settle()
}

const replyField = '.inbox-item-pane textarea[aria-label="Message"]'

function readSettled() {
  return {
    ...readScreen(),
    // The time of day depends on when the test runs.
    band:
      text('.settled-band-text')?.replace(/(?<=· [a-z ]+ )\d\d:\d\d/u, 'now') ??
      null,
    rowKind: text('[data-session-row][aria-current="true"] .inbox-item-kind'),
    counts: [text('.inbox-title-count'), text('.inbox-item-group-count')],
  }
}

const resolvedAt = '2020-01-01T10:20:00'

function todoRecord(rejected?: boolean): ReferencedCard {
  return {
    reference: 'a/todo-1',
    title: 'Check a 1',
    state: 'done',
    resolvedAt,
    ...(rejected === undefined ? {} : { rejected }),
  }
}

it.each([
  {
    name: 'done elsewhere',
    records: [todoRecord()],
    band: 'To-do · done Jan 1, 2020 10:20',
    rowKind: 'Done',
  },
  {
    name: 'rejected',
    records: [todoRecord(true)],
    band: 'To-do · rejected Jan 1, 2020 10:20',
    rowKind: 'Rejected',
  },
  {
    name: 'settled with no record to read',
    records: [],
    band: 'To-do · done now',
    rowKind: 'Done',
  },
])(
  'says above the reply box that a to-do was $name',
  async ({ records, band, rowKind }) => {
    cardRecords = records
    await render([session('a', [1]), session('b', [1])])
    await focus(replyField)
    await publish([session('a', [], 'in_progress'), session('b', [1])])

    expect(readSettled()).toEqual({
      ...settledScreen('Check a 1'),
      band,
      rowKind,
      counts: ['1', '1'],
    })
  },
)

function settledPermission(
  outcome: SettledPermission['outcome'],
): SettledPermission {
  return { requestId: 'sample-request', outcome, settledAt: resolvedAt }
}

function waitingPermission(kind: 'Approve' | 'Plan'): Session {
  return waitingFor({
    kind,
    requestId: 'sample-request',
    title: 'Run the sample script',
  })
}

function readSettledPermission() {
  return {
    ...readSettled(),
    cross: element('.settled-band-result svg').classList.contains('lucide-x'),
  }
}

it.each([
  {
    kind: 'Approve',
    result: 'approved',
    rowKind: 'Approved',
    cross: false,
  },
  { kind: 'Plan', result: 'rejected', rowKind: 'Rejected', cross: true },
  { kind: 'Approve', result: 'no answer', rowKind: 'No answer', cross: true },
] as const)(
  'says that $kind ended as $result',
  async ({ kind, result, rowKind, cross }) => {
    cardSeqs = []
    await render([waitingPermission(kind), session('b', [1])])
    await focus(replyField)
    settledPermissions = [settledPermission(result)]
    await publish([session('a', [], 'in_progress'), session('b', [1])])

    expect(readSettledPermission()).toEqual({
      ...settledScreen('Run the sample script'),
      band: `${kind} · ${result} Jan 1, 2020 10:20`,
      rowKind,
      counts: ['1', '1'],
      cross,
    })
  },
)

// The band while only an earlier request has a result, once its own result
// arrives, and after that drops out.
async function bandsOfSettledApproval() {
  cardSeqs = []
  await render([waitingPermission('Approve'), session('b', [1])])
  await focus(replyField)
  const settledSessions = [session('a', [], 'in_progress'), session('b', [1])]
  const earlier = {
    ...settledPermission('rejected'),
    requestId: 'earlier-request',
  }
  settledPermissions = [earlier]
  await publish(settledSessions)
  const unknown = readSettled().band
  settledPermissions = [earlier, settledPermission('approved')]
  await publish(settledSessions)
  const recorded = readSettled().band
  settledPermissions = []
  await publish(settledSessions)

  return { unknown, recorded, afterwards: readSettled().band }
}

it('keeps the first recorded result of an approval', async () => {
  expect(await bandsOfSettledApproval()).toEqual({
    unknown: 'Approve · answered now',
    recorded: 'Approve · approved Jan 1, 2020 10:20',
    afterwards: 'Approve · approved Jan 1, 2020 10:20',
  })
})

it.each([
  {
    name: 'its answer',
    picked: false,
    answer: 'East',
    word: 'answered',
    detail: ' · East',
  },
  {
    name: 'its answer over the one picked here',
    picked: true,
    answer: 'East',
    word: 'answered',
    detail: ' · East',
  },
  {
    name: 'that it got none',
    picked: false,
    answer: null,
    word: 'no answer',
    detail: '',
  },
])(
  'says of a question ended elsewhere $name, and sends nothing from it',
  async ({ picked, answer, word, detail }) => {
    const asked = (
      given: string | null,
    ): Extract<ChatItem, { type: 'question' }> => ({
      type: 'question',
      questions: [
        {
          question: 'Which sample region?',
          choices: [{ label: 'East' }, { label: 'West' }],
          // A number key answers only a lone question that takes one choice,
          // and a choice picked without being sent needs more than one.
          multi_select: picked,
          answer: given,
        },
      ],
    })
    cardSeqs = []
    chatMessages = [{ ...asked(null), requestId: 'sample-request' }]
    await render([askingSession('sample-request'), session('b', [1])])
    if (picked) {
      // The second choice, West.
      await clickElement(
        element('.chat-question-choice-row:nth-child(2) button'),
      )
    }
    await focus(replyField)
    chatMessages = [{ ...asked(answer), cancelled: answer === null }]
    await publish([session('a', [], 'in_progress'), session('b', [1])])
    await press('1')
    await press('Escape', element('.chat-question-card'))

    const actual = () => ({
      band: readSettled().band,
      pressed: Array.from(
        container.querySelectorAll('.chat-question-choices button'),
        (choice) => choice.getAttribute('aria-pressed'),
      ),
      sent: operations,
    })
    expect(actual()).toEqual({
      band: `Question · ${word} now${detail}`,
      pressed: [answer === null ? 'false' : 'true', 'false'],
      sent: [],
    })
  },
)

it('marks the option chosen elsewhere and answers no proposal from a settled item', async () => {
  cardSeqs = []
  otherCards = [
    {
      type: 'proposal',
      seq: 1,
      title: 'Pick a sample',
      summary: null,
      options: ['Small', 'Large'].map((label) => ({
        label,
        description: null,
        pros: [],
        cons: [],
        recommended: false,
      })),
      answer: null,
      resolved: false,
      resolution: null,
      comment: null,
      createdAt: '2020-01-01T00:00:00.000Z',
    },
  ]
  cardRecords = [
    {
      reference: 'a/proposal-1',
      title: 'Pick a sample',
      state: 'answered',
      resolvedAt,
      options: [
        { label: 'Small', chosen: false },
        { label: 'Large', chosen: true },
      ],
    },
  ]
  await render([
    waitingFor({ kind: 'Proposal', seq: 1, title: 'Pick a sample' }),
  ])
  // Picked but not sent, which must not read as the answer given elsewhere.
  await clickElement(element('.chat-proposal-option'))
  await focus('.chat-proposal-comment')
  await publish([session('a', [], 'in_progress')])
  await act(async () => {
    await userEvent.keyboard('{Meta>}{Enter}{/Meta}')
  })
  await clickElement(element('.chat-proposal-option'))

  const actual = () => ({
    band: readSettled().band,
    checked: Array.from(
      container.querySelectorAll<HTMLInputElement>(
        '.chat-proposal-option input',
      ),
      (option) => option.checked,
    ),
    disabled: ['Choose', 'Ask for another option'].map(
      (label) => button(label).disabled,
    ),
    typing: document.activeElement === element('.chat-proposal-comment'),
    sent: operations,
  })
  expect(actual()).toEqual({
    band: 'Proposal · answered Jan 1, 2020 10:20 · Large',
    checked: [false, true],
    disabled: [true, true],
    typing: true,
    sent: [],
  })
})

it('keeps the comment of a settled to-do open and its buttons shut', async () => {
  await render([session('a', [1]), session('b', [1])])
  await focus(cardComment)
  await publish([session('a', [], 'in_progress'), session('b', [1])])

  const actual = () => ({
    disabled: ['Mark done', 'Reject'].map((label) => button(label).disabled),
    typing: document.activeElement === element(cardComment),
  })
  expect(actual()).toEqual({ disabled: [true, true], typing: true })
})

it('keeps how a question ended while the same one is asked and answered again', async () => {
  cardSeqs = []
  const ended = { ...askedQuestion(), cancelled: true }
  chatMessages = [askedQuestion('sample-request')]
  await render([askingSession('sample-request'), session('b', [1])])
  await focus(replyField)
  chatMessages = [ended]
  await publish([session('a', [], 'in_progress'), session('b', [1])])
  const timedOut = readSettled().band
  chatMessages = [ended, askedQuestion('sample-request-again')]
  await publish([askingSession('sample-request-again'), session('b', [1])])
  const askedAgain = readSettled().band
  chatMessages = [ended, askedQuestion(undefined, 'West')]
  await publish([session('a', [], 'in_progress'), session('b', [1])])

  const bands = () => ({
    timedOut,
    askedAgain,
    answeredAgain: readSettled().band,
  })
  expect(bands()).toEqual({
    timedOut: 'Question · no answer now',
    askedAgain: 'Question · no answer now',
    answeredAgain: 'Question · no answer now',
  })
})

// Without a request ID, a waiting question looks like one that ended with no
// result, when the session is heard of before its conversation.
it('says the answer of a question that arrives after it is settled', async () => {
  cardSeqs = []
  chatMessages = [askedQuestion()]
  await render([askingSession(), session('b', [1])])
  await focus(replyField)
  await publish([session('a', [], 'in_progress'), session('b', [1])])
  chatMessages = [askedQuestion(undefined, 'East')]
  await publish([session('a', [], 'in_progress'), session('b', [1])])

  expect(readSettled().band).toBe('Question · answered now · East')
})

it.each([
  {
    name: 'a question',
    waiting: askingSession(),
    message: askedQuestion(),
    band: 'Question · answered now',
  },
  {
    name: 'a permission request',
    waiting: waitingFor({
      kind: 'Approve',
      requestId: 'sample-request',
      tool: 'Bash',
    }),
    message: {
      type: 'permission' as const,
      requestId: 'sample-request',
      tool: 'Bash',
      description: 'Run the sample script',
    },
    band: 'Approve · answered now',
  },
])(
  'adds no control to $name that could not be answered here once settled',
  async ({ waiting, message, band }) => {
    cardSeqs = []
    chatMessages = [message]
    await render([waiting, session('b', [1])])
    await focus(replyField)
    await publish([session('a', [], 'in_progress'), session('b', [1])])

    const actual = () => ({
      band: readSettled().band,
      controls: container.querySelectorAll(
        '.inbox-item-pane :is(.chat-question-composer, .chat-question-actions, .permission-actions)',
      ).length,
    })
    expect(actual()).toEqual({ band, controls: 0 })
  },
)

it('starts no command from a settled card, and leaves a count to be cancelled', async () => {
  respondToOperation = () => Promise.resolve(json({ cwd: '~/src/example' }))
  cardSeqs = []
  otherCards = [
    {
      type: 'todo',
      seq: 1,
      title: 'Check a 1',
      detail: [
        '```sh\necho first\n```',
        '```sh\necho second\n```',
        'Then `! echo inline`.',
      ].join('\n\n'),
      completed: false,
      resolution: null,
      comment: null,
      createdAt: '2020-01-01T00:00:00.000Z',
    },
  ]
  replyText = '```sh\necho reply\n```'
  await render([session('a', [1]), session('b', [1])])
  await clickElement(element('.chat-todo-card .code-block-run-button'))
  await focus(replyField)
  await publish([session('a', [], 'in_progress'), session('b', [1])])
  await clickElement(element('.chat-todo-card .command-code'))

  const disabled = (selector: string) =>
    document.querySelector<HTMLButtonElement>(selector)?.disabled ?? null
  // The command frame is portaled out of `container`.
  const look = (selector: string) => {
    const found = document.querySelector(selector)
    if (found === null) return null
    const { opacity, cursor } = getComputedStyle(found)
    return { opacity, cursor }
  }
  const actual = () => ({
    cardRun: disabled('.chat-todo-card .code-block-run-button'),
    inlineRun: disabled('.command-frame-run'),
    inlineRunLook: look('.command-frame-run'),
    replyRun: disabled('.inbox-item-pane-reply .code-block-run-button'),
    cancel: disabled('.chat-todo-card .code-block-cancel-button'),
  })
  expect(actual()).toEqual({
    cardRun: true,
    inlineRun: true,
    inlineRunLook: { opacity: '0.45', cursor: 'default' },
    replyRun: false,
    cancel: false,
  })
})

it('keeps both buttons of a question that could be answered here, shut once settled', async () => {
  cardSeqs = []
  chatMessages = [askedQuestion('sample-request')]
  await render([askingSession('sample-request'), session('b', [1])])
  await focus(replyField)
  await publish([session('a', [], 'in_progress'), session('b', [1])])

  const actual = () => ({
    disabled: ['No answer (Esc)', 'Send answers'].map(
      (label) => button(label).disabled,
    ),
    typing: document.activeElement === element(replyField),
  })
  expect(actual()).toEqual({ disabled: [true, true], typing: true })
})

it('keeps the row of a settled item between its neighbours', async () => {
  // Newest first, so that the sessions are listed as a, b, c.
  const waitingSince = (id: string, second: number): Session => ({
    ...session(id, []),
    kind: 'Todo',
    waitingItems: [
      {
        kind: 'Todo',
        since: `2020-01-01T00:00:0${String(second)}.000Z`,
        seq: 1,
        title: `Check ${id} 1`,
      },
    ],
  })
  const a = waitingSince('a', 3)
  const b = waitingSince('b', 2)
  const c = waitingSince('c', 1)
  cardSeqs = [1]
  await render([a, b, c])
  await press('j')
  await focus(replyField)
  await publish([a, session('b', [], 'in_progress'), c])

  const actual = () => ({
    rows: Array.from(
      container.querySelectorAll('[data-session-row] .inbox-item-title'),
      (title) => title.textContent,
    ),
    selected: readScreen().selectedRow,
  })
  expect(actual()).toEqual({
    rows: ['Check a 1', 'Check b 1', 'Check c 1'],
    selected: 'Check b 1',
  })
})

it('shuts the way into crit from a settled review', async () => {
  cardSeqs = []
  await render([reviewSession(false), session('b', [1])])
  await focus(replyField)
  await publish([session('a', [], 'in_progress'), session('b', [1])])

  const actual = () => ({
    band: readSettled().band,
    disabled: button('Review in crit →').disabled,
  })
  expect(actual()).toEqual({ band: 'Review · reviewed now', disabled: true })
})

it('shuts the buttons of a permission approved elsewhere', async () => {
  offersPermission = true
  cardSeqs = []
  chatMessages = [
    {
      type: 'permission',
      requestId: 'sample-request',
      tool: 'Bash',
      description: 'Run the sample script',
    },
  ]
  await render([
    waitingFor({ kind: 'Approve', requestId: 'sample-request', tool: 'Bash' }),
    session('b', [1]),
  ])
  await focus(replyField)
  await publish([session('a', [], 'in_progress'), session('b', [1])])

  const actual = () => ({
    band: readSettled().band,
    disabled: ['Approve', 'Reject'].map((label) => button(label).disabled),
    sent: operations,
  })
  expect(actual()).toEqual({
    band: 'Approve · answered now',
    disabled: [true, true],
    sent: [],
  })
})

it('moves on from a settled item on Next item, which takes its band and row', async () => {
  await render([session('a', [1]), session('b', [1])])
  await focus(replyField)
  await publish([session('a', [], 'in_progress'), session('b', [1])])
  await pointerClick('Next item')

  expect(readSettled()).toEqual({
    ...itemScreen('Check b 1', '1 of 1'),
    band: null,
    rowKind: 'To-do',
    counts: ['1', '1'],
  })
})

it('says nothing of an item that only left the list', async () => {
  await render([session('a', [1]), session('b', [1])])
  await focus(replyField)
  await publish([session('a', [1], 'in_progress'), session('b', [1])])

  expect(readSettled()).toEqual({
    ...itemScreen('Check a 1', null),
    band: null,
    rowKind: null,
    counts: ['1', '1'],
  })
})

it('says the same of an item settled here, once something is typed', async () => {
  let succeed: () => void = () => undefined
  respondToOperation = () =>
    new Promise((resolve) => {
      succeed = () => {
        resolve(new Response(null, { status: 204 }))
      }
    })
  await render([session('a', [1]), session('b', [1])])
  await click('Mark done')
  await fillReply('Then check the sample logs')
  succeed()
  await settle()
  await publish([session('a', [], 'in_progress'), session('b', [1])])

  expect(readSettled()).toEqual({
    ...settledScreen('Check a 1'),
    band: 'To-do · done now',
    rowKind: 'Done',
    counts: ['1', '1'],
  })
})

it('says when a pull request was merged elsewhere', async () => {
  await render([mergeSession()])
  await focus(replyField)
  await publish([
    mergeSession(false, { state: 'Merged', closedAt: resolvedAt }),
  ])

  expect(readSettled()).toEqual({
    ...settledScreen('PR #12 Limit the retries'),
    band: 'Merge · merged Jan 1, 2020 10:20',
    rowKind: 'Merged',
    counts: ['0', '0'],
  })
})

it('sends what is pressed outside the cards of a settled item', async () => {
  await render([session('a', [1]), session('b', [1])])
  await focus(replyField)
  await publish([session('a', [], 'in_progress'), session('b', [1])])
  await pointerClick('Open conversation ↗')

  expect(readScreen()).toEqual(conversationScreen('Session a'))
})

it.each([
  {
    name: 'leaves a settled item once a reply typed there is sent',
    respond: () => Promise.resolve(json({})),
    expected: itemScreen('Check b 1', '1 of 1'),
  },
  {
    name: 'keeps a settled item whose reply failed while the field has the focus',
    respond: failure,
    expected: settledScreen('Check a 1'),
  },
])('$name', async ({ respond, expected }) => {
  respondToOperation = respond
  await render([session('a', [1]), session('b', [1])])
  await fillReply('Retry the sample job')
  await publish([session('a', [], 'in_progress'), session('b', [1])])
  await act(async () => {
    await userEvent.keyboard('{Enter}')
  })
  await settle()

  expect(readScreen()).toEqual(expected)
})

it.each([
  { name: 'after the reply is sent', typesWhileSending: false },
  { name: 'while the reply is being sent', typesWhileSending: true },
])(
  'keeps a settled item while the next reply, typed $name, has the focus',
  async ({ typesWhileSending }) => {
    let succeed: () => void = () => undefined
    respondToOperation = () =>
      new Promise((resolve) => {
        succeed = () => {
          resolve(json({}))
        }
      })
    const finishSending = async () => {
      succeed()
      await settle()
    }
    await render([session('a', [1]), session('b', [1])])
    await fillReply('Retry the sample job')
    await act(async () => {
      await userEvent.keyboard('{Enter}')
    })
    await settle()
    if (!typesWhileSending) await finishSending()
    await fillReply('Then check the sample logs')
    if (typesWhileSending) await finishSending()
    await publish([session('a', [], 'in_progress'), session('b', [1])])
    const typing = readScreen()
    await blur()

    const screens = () => ({ typing, left: readScreen() })
    expect(screens()).toEqual({
      typing: settledScreen('Check a 1'),
      left: itemScreen('Check b 1', '1 of 1'),
    })
  },
)

it('shows the empty screen until an item arrives', async () => {
  await render([session('a', [], 'in_progress')])
  const nothing = readScreen()
  await publish([session('a', [1])])

  expect(nothing).toEqual({
    item: null,
    position: null,
    selectedRow: null,
    empty: 'Nothing is waiting for you.',
    conversation: null,
  })
  expect(readScreen()).toEqual(itemScreen('Check a 1', '1 of 1'))
})

it('opens a session without a row full width from its URL, and the first item on return', async () => {
  window.history.replaceState(null, '', '/?session=b')
  await render([session('a', [1]), session('b', [], 'in_progress')])
  const fromUrl = readScreen()
  await clickElement(element('.view-switch-button'))

  expect(fromUrl).toEqual(conversationScreen('Session b'))
  expect(readScreen()).toEqual(itemScreen('Check a 1', '1 of 1'))
})

it('comes back to the same item from its conversation, which alone names the message keys', async () => {
  await render([session('a', [1]), session('b', [1])])
  await press('j')
  const itemHint = text('.composer-key-hint2')
  await click('Open conversation ↗')
  const opened = readScreen()
  const conversationHint = text('.composer-key-hint2')
  await clickElement(element('.view-switch-button'))

  expect(itemHint).toBe(null)
  expect(opened).toEqual(conversationScreen('Session b'))
  expect(conversationHint).toBe('⌥↑ / ⌥↓ My messages')
  expect(readScreen()).toEqual(itemScreen('Check b 1', '2 of 2'))
})

it.each([
  { label: 'Review in crit →', document: false, tab: 'crit' },
  { label: 'Open drafts →', document: true, tab: 'review-document' },
])(
  'opens the $tab tab of the conversation from a review',
  async ({ label, document, tab }) => {
    await render([reviewSession(document)])
    await click(label)

    const actual = () => ({
      ...readScreen(),
      selectedTab:
        container.querySelector(
          '[id^="session-view-tab-"][aria-selected="true"]',
        )?.id ?? null,
    })
    expect(actual()).toEqual({
      ...conversationScreen('Session a'),
      selectedTab: `session-view-tab-${tab}`,
    })
  },
)

it('keeps the edits of a draft after leaving its conversation', async () => {
  vi.stubGlobal(
    'fetch',
    reviewDraftFetch(
      {
        kind: 'pr_draft',
        target: { repository: 'example/service', branch: 'feature/sample' },
      },
      { frontmatter: { title: 'Original title' }, body: 'Sample body.' },
    ),
  )
  const titleBox = () =>
    vi.waitFor(async () => {
      await settle()
      const textarea = container.querySelector<HTMLTextAreaElement>(
        'textarea[aria-label="Draft title"]',
      )
      if (textarea === null) throw new Error('Draft title not found')
      return textarea
    })
  await render([reviewSession(true)])
  await click('Open drafts →')
  const title = await titleBox()
  await act(async () => {
    await userEvent.fill(title, 'My title')
  })
  await clickElement(element('.view-switch-button'))
  await click('Open drafts →')

  expect((await titleBox()).value).toEqual('My title')
})

it('shows the title of the posted issue in the toast', async () => {
  const references: typeof fetch = (input, init) =>
    input === '/api/references'
      ? Promise.resolve(
          json({
            github: {
              found: [
                {
                  reference: 'example/service#12',
                  title: 'Limit the retries',
                  kind: 'issue',
                  state: 'open',
                },
              ],
              failed: [],
            },
          }),
        )
      : fetchMock(input, init)
  vi.stubGlobal(
    'fetch',
    reviewDraftFetch(
      {
        kind: 'issue_comment',
        target: { repository: 'example/service', issueNumber: 12 },
      },
      { frontmatter: {}, body: 'Sample comment.' },
      references,
    ),
  )
  const url = 'https://github.com/example/service/issues/12#issuecomment-1'
  respondToOperation = () => Promise.resolve(json({ url }))
  await render([reviewSession(true)])
  await click('Open drafts →')
  await vi.waitFor(async () => {
    await settle()
    await click('Post comment')
  })

  // The conversation line links the item too.
  const actual = () => {
    const link = document.querySelector(
      '.async-action-toast-stack a.async-action-result-link',
    )
    return {
      said: link?.closest('strong')?.textContent,
      href: link?.getAttribute('href'),
    }
  }
  await vi.waitFor(async () => {
    await settle()
    expect(actual()).toEqual({
      said: 'Posted comment on example/service#12 Limit the retries',
      href: url,
    })
  })
})

const draftIds = ['first-draft', 'second-draft']

function twoDraftSession(reviewDocumentIds: string[] = draftIds): Session {
  return { ...reviewSession(true), reviewDocumentIds }
}

const twoDraftFetch: typeof fetch = (input, init) => {
  const { pathname } = new URL(
    input instanceof Request ? input.url : input,
    'http://localhost',
  )
  const summaries = draftIds.map((id) => ({
    id,
    kind: 'pr_draft',
    target: { repository: 'example/service', branch: `feature/${id}` },
    canSave: true,
    canFinish: true,
  }))
  if (pathname.endsWith('/review-documents')) {
    return Promise.resolve(json(summaries))
  }
  const id = draftIds.find((draftId) =>
    pathname.endsWith(`/review-documents/${draftId}`),
  )
  return id === undefined
    ? fetchMock(input, init)
    : Promise.resolve(
        json({
          id,
          revision: 'sample-revision',
          frontmatter: { title: `Title of ${id}` },
          body: 'Sample body.',
        }),
      )
}

async function draftTitleBox(value: string) {
  return vi.waitFor(async () => {
    await settle()
    const textarea = container.querySelector<HTMLTextAreaElement>(
      'textarea[aria-label="Draft title"]',
    )
    if (textarea === null) throw new Error('Draft title not found')
    expect(textarea.value).toEqual(value)
    return textarea
  })
}

async function leaveForSession(title: string) {
  await clickElement(element('.view-switch-button'))
  const row = Array.from(
    container.querySelectorAll<HTMLElement>('[data-session-row]'),
  ).find(
    (candidate) =>
      candidate.querySelector('.inbox-item-title')?.textContent === title,
  )
  if (row === undefined) throw new Error(`Row not found: ${title}`)
  await clickElement(row)
}

// Edits the second draft, has the editor refuse `button`, and leaves its tab.
async function refuseSecondDraft(
  button: string,
  showItem: () => Promise<void> = () => Promise.resolve(),
) {
  vi.stubGlobal('fetch', twoDraftFetch)
  respondToOperation = () =>
    Promise.resolve(
      new Response(
        JSON.stringify({
          error: 'Sample refusal',
          code: 'review_editor_unresponsive',
        }),
        { status: 409, headers: { 'Content-Type': 'application/json' } },
      ),
    )
  await render([twoDraftSession(), session('b', [1])])
  await showItem()
  await click('Open drafts →')
  await draftTitleBox('Title of first-draft')
  await clickElement(element('button[aria-label="Next draft"]'))
  const title = await draftTitleBox('Title of second-draft')
  await act(async () => {
    await userEvent.fill(title, 'My title')
  })
  await click(button)
  await clickElement(element('#session-view-tab-conversation'))
}

function selectedTab() {
  return (
    container.querySelector('[id^="session-view-tab-"][aria-selected="true"]')
      ?.id ?? null
  )
}

async function openDraftFrom(surface: string) {
  await clickElement(
    await vi.waitFor(async () => {
      await settle()
      return element(`${surface} .async-action-controls--open-draft button`)
    }),
  )
}

async function openActivity() {
  await clickElement(element('button[aria-label^="Activity,"]'))
}

it.each([
  {
    from: 'the toast in another session',
    button: 'Create PR',
    refused: 'create PR',
    surface: '.async-action-toast-stack',
    leave: () => leaveForSession('Check b 1'),
  },
  {
    from: 'the line in the conversation',
    button: 'Create PR',
    refused: 'create PR',
    surface: '.async-action-item--line',
    leave: () => Promise.resolve(),
  },
  {
    from: 'the row in Activity',
    button: 'Send back',
    refused: 'send back',
    surface: '.async-action-activity',
    leave: async () => {
      await clickElement(element('.view-switch-button'))
      await openActivity()
    },
  },
])(
  'returns to the refused draft from $from',
  async ({ button, refused, surface, leave }) => {
    await refuseSecondDraft(button)
    await leave()
    await openDraftFrom(surface)
    await draftTitleBox('My title')

    const actual = () => ({
      conversation: text('.conversation-pane h1'),
      tab: selectedTab(),
      refusal: text('.review-document-editor-unsaved strong'),
      activity: container.querySelector('.async-action-activity') !== null,
    })
    expect(actual()).toEqual({
      conversation: 'Session a',
      tab: 'session-view-tab-review-document',
      refusal: `Did not ${refused} · the editor in tmux is not responding`,
      activity: false,
    })
  },
)

it('opens only the conversation once the refused draft has closed', async () => {
  await refuseSecondDraft('Create PR')
  await leaveForSession('Check b 1')
  await publish([twoDraftSession(['first-draft']), session('b', [1])])
  await openDraftFrom('.async-action-toast-stack')
  const readPlace = () => ({
    conversation: text('.conversation-pane h1'),
    tab: selectedTab(),
  })
  const opened = readPlace()
  await publish([
    twoDraftSession(['first-draft', 'third-draft']),
    session('b', [1]),
  ])

  const places = () => ({ opened, afterNextDraft: readPlace() })
  expect(places()).toEqual({
    opened: {
      conversation: 'Session a',
      tab: 'session-view-tab-conversation',
    },
    afterNextDraft: {
      conversation: 'Session a',
      tab: 'session-view-tab-conversation',
    },
  })
})

it('does not return to the refused draft again after opening it', async () => {
  await refuseSecondDraft('Create PR')
  await openDraftFrom('.async-action-toast-stack')
  await draftTitleBox('My title')
  await leaveForSession('Check b 1')
  await publish([twoDraftSession(['second-draft']), session('b', [1])])

  const readPlace = () => ({
    item: text('.inbox-item-pane h2'),
    conversation: text('.conversation-pane h1'),
  })
  expect(readPlace()).toEqual({ item: 'Check b 1', conversation: null })
})

it('stays where it is when the refused session is gone', async () => {
  await refuseSecondDraft('Create PR')
  await leaveForSession('Check b 1')
  await publish([session('b', [1])])
  const readPlace = () => ({
    path: window.location.pathname + window.location.search,
    conversation: text('.conversation-pane h1'),
  })
  const before = readPlace()
  await openDraftFrom('.async-action-toast-stack')

  expect(readPlace()).toEqual(before)
})

it('keeps a reply draft while moving between items', async () => {
  await render([session('a', [1]), session('b', [1])])
  await fillReply('Retry the sample job')
  replyBox().blur()
  await press('j')
  const other = replyBox().value
  await press('k')

  expect(other).toEqual('')
  expect(replyBox().value).toEqual('Retry the sample job')
})

it.each([
  { key: 'e', selector: '.session-close-confirmation-session strong' },
  { key: 'l', selector: '.later-menu-session-title' },
])(
  'applies $key to the session of the shown item',
  async ({ key, selector }) => {
    await render([session('a', [1]), session('b', [1])])
    await press('j')
    await press(key)

    expect(document.querySelector(selector)?.textContent).toBe('Session b')
  },
)

function readClose() {
  return {
    ...readScreen(),
    confirming:
      document.querySelector('.session-close-confirmation-session strong')
        ?.textContent ?? null,
  }
}

it('closes the session of a merge item that left the folded Later', async () => {
  await render([mergeSession()])
  await publish([mergeSession(false)])
  await press('e')

  const expected = {
    ...itemScreen('PR #12 Limit the retries', null),
    confirming: 'Session m',
  }
  expect(readClose()).toEqual(expected)
})

it('closes the session of an item the filter left out', async () => {
  await render([session('a', [1]), { ...session('b', [1]), project: 'worker' }])
  await clickElement(element('.inbox-filter-open'))
  await act(async () => {
    await userEvent.fill(
      element('[aria-label="Inbox filter query"]'),
      'project:worker',
    )
    await userEvent.keyboard('{Enter}')
  })
  await settle()
  await press('e')

  const expected = {
    ...itemScreen('Check a 1', null),
    confirming: 'Session a',
  }
  expect(readClose()).toEqual(expected)
})

it('does not close a session whose conversation stays after Later is folded', async () => {
  await render([session('a', [1]), session('l', [], 'later')])
  await clickElement(element('.later-collapsed-row'))
  await clickRow('session')
  await clickElement(element('.later-collapsed-row'))
  await press('e')

  const actual = () => ({
    ...readClose(),
    laterExpanded: element('.later-collapsed-row').getAttribute(
      'aria-expanded',
    ),
  })
  expect(actual()).toEqual({
    ...conversationScreen('Session l'),
    confirming: null,
    laterExpanded: 'false',
  })
})

const replyAreaLandmarks = [
  ['.conversation-restart-pending', 'restart band'],
  ['.inbox-item-pane-footer', 'divider'],
  ['.conversation-ended:not(.conversation-restart-pending)', 'ended banner'],
  ['.conversation-startup-pending', 'resuming'],
  ['.stuck-session-band', 'stuck band'],
  ['.conversation-status-band', 'status band'],
  ['.conversation-composer', 'reply box'],
] as const

function readReplyArea() {
  const selector = replyAreaLandmarks.map(([match]) => match).join(',')
  return Array.from(
    element('.inbox-item-pane').querySelectorAll(selector),
    (found) =>
      replyAreaLandmarks.find(([match]) => found.matches(match))?.[1] ?? null,
  )
}

it.each([
  {
    name: 'shows the reply box under the divider',
    restartWhenIdle: false,
    overrides: {},
    expected: ['divider', 'reply box'],
  },
  {
    name: 'keeps the reply box below the band of a pending restart',
    restartWhenIdle: true,
    overrides: {},
    expected: ['restart band', 'divider', 'reply box'],
  },
  {
    name: 'replaces the reply box of an ended session',
    restartWhenIdle: false,
    overrides: { message: false },
    expected: ['divider', 'ended banner'],
  },
  {
    name: 'replaces the reply box of a starting session',
    restartWhenIdle: false,
    overrides: { startup: 'pending' },
    expected: ['divider', 'resuming'],
  },
  {
    name: 'replaces the reply box of a session that failed to start',
    restartWhenIdle: false,
    overrides: { startup: 'stuck' },
    expected: ['divider', 'stuck band'],
  },
  {
    name: 'leaves out the reply box of an ended session with a pending restart',
    restartWhenIdle: true,
    overrides: { message: false },
    expected: ['divider', 'restart band'],
  },
])('$name', async ({ restartWhenIdle, overrides, expected }) => {
  vi.stubGlobal('fetch', ((input, init) => {
    const { pathname } = new URL(
      input instanceof Request ? input.url : input,
      'http://localhost',
    )
    return pathname.endsWith('/actions')
      ? Promise.resolve(
          json({
            message: true,
            answerQuestion: true,
            interrupt: false,
            openInTerminal: false,
            rewind: false,
            ...overrides,
          }),
        )
      : fetchMock(input, init)
  }) satisfies typeof fetch)
  await render([{ ...session('a', [1]), restartWhenIdle }])
  await clickRow('item')

  expect(readReplyArea()).toEqual(expected)
})

it('moves to the reply box on i', async () => {
  await render([session('a', [1])])
  await press('i')

  expect(document.activeElement).toBe(replyBox())
})

it.each([
  {
    name: 'answers with the choice of a digit key',
    key: '2',
    target: () => window,
    body: {
      requestId: 'sample-request',
      answers: { 'Which sample region?': 'West' },
    },
  },
  {
    name: 'skips the question on Esc',
    key: 'Escape',
    target: () => element('.chat-question-card button'),
    body: { requestId: 'sample-request', skip: true },
  },
])('$name', async ({ key, target, body }) => {
  cardSeqs = []
  chatMessages = [askedQuestion('sample-request')]
  await render([askingSession('sample-request')])
  await press(key, target())

  const expected = [{ path: '/api/sessions/a/answer', body }]
  expect(operations).toEqual(expected)
})

it('says where to answer a question that has no request ID', async () => {
  cardSeqs = []
  chatMessages = [askedQuestion()]
  await render([askingSession()])

  expect(text('.inbox-item-pane .conversation-terminal-fallback span')).toBe(
    'Answer in terminal to continue.',
  )
})

it('leaves the information column shortcut alone while an item is shown', async () => {
  await render([session('a', [1])])
  const event = new KeyboardEvent('keydown', {
    key: '.',
    metaKey: true,
    bubbles: true,
    cancelable: true,
  })
  act(() => {
    window.dispatchEvent(event)
  })

  expect(event.defaultPrevented).toBe(false)
})

it('keeps an answered card on screen while its item is still listed', async () => {
  await render([session('a', [1])])
  cardSeqs = []
  replyText = 'Second reply'
  await publish([session('a', [1])])

  const actual = () => ({
    doneButtons: Array.from(
      container.querySelectorAll('button'),
      (button) => button.textContent,
    ).filter((label) => label === 'Mark done'),
    reply: text('.inbox-item-pane-reply p'),
  })
  expect(actual()).toEqual({
    doneButtons: ['Mark done'],
    reply: 'Second reply',
  })
})

it('shows a pull request to merge without a card, and keeps it once no longer ready', async () => {
  await render([mergeSession()])
  const opened = readMergeItem()
  await clickRow('item')
  const picked = readMergeItem()
  await publish([mergeSession(false)])

  expect(opened).toEqual(mergeItem('1 of 1'))
  expect(picked).toEqual(mergeItem('1 of 1'))
  expect(readMergeItem()).toEqual(mergeItem(null))
})

it('opens the conversation from the Later row of a session with a pull request to merge', async () => {
  await render([mergeSession()])
  await clickElement(element('.later-collapsed-row'))
  await clickRow('session')
  const fromLater = readSides()
  await clickRow('item')

  const expectedLater = { conversation: 'Session m', selected: ['session'] }
  const expectedMerge = { conversation: null, selected: ['item'] }
  expect(fromLater).toEqual(expectedLater)
  expect(readSides()).toEqual(expectedMerge)
})

const mergeTitle = 'PR #12 Limit the retries'

const mergeRequest = (sessionId: string, expectedHeadSha = 'sample-head') => ({
  path: `/api/sessions/${sessionId}/pull-requests/12/merge`,
  body: { owner: 'example', repo: 'service', expectedHeadSha },
})

// Listed above the other items, as the newest wait.
function newestMergeSession(headSha = 'sample-head') {
  return mergeSession(true, {
    headSha,
    readyToMergeSince: '2021-01-01T00:00:00.000Z',
  })
}

// Another session with the same pull request, whose conversation can merge it.
function otherMergingSession(): Session {
  return {
    ...session('p', [1]),
    pullRequests: mergeSession(false).pullRequests ?? [],
  }
}

function readMergeControls() {
  return {
    ...readScreen(),
    checks: text('.inbox-item-merge-checks'),
    merge: text('.inbox-item-merge > :last-child'),
  }
}

function mergeControls(
  merge: string | null,
  position: string | null,
  checks: string | null = 'CI passed · No conflicts',
) {
  return { ...itemScreen(mergeTitle, position), checks, merge }
}

async function userClick(selector: string) {
  await act(async () => {
    await userEvent.click(element(selector))
  })
  await settle()
}

async function confirmMerge() {
  await userClick('.inbox-item-merge button')
  await userClick('.confirm-dialog-confirm')
}

// Holds the merge request until the returned function is called.
function deferMerge() {
  let resolveRequest: (response: Response) => void = () => undefined
  respondToOperation = () =>
    new Promise((resolve) => {
      resolveRequest = resolve
    })
  return async () => {
    resolveRequest(json({ result: 'merged' }))
    await settle()
  }
}

function staleHead() {
  return Promise.resolve(
    new Response(
      JSON.stringify({ error: 'PR #12 head changed since confirmation.' }),
      { status: 409 },
    ),
  )
}

// Merges from the conversation of `otherMergingSession`, then returns to the
// merge item.
async function mergeFromOtherConversation() {
  await press('j')
  await click('Open conversation ↗')
  // The information column covers the band at the width of the test.
  await clickElement(element('.merge-band-action'))
  await userClick('.confirm-dialog-confirm')
  await clickElement(element('.view-switch-button'))
  await press('k')
}

it('merges from the item and opens the next one once it leaves', async () => {
  const succeed = deferMerge()
  await render([newestMergeSession(), session('a', [1])])
  const ready = {
    ...readMergeControls(),
    links: Array.from(
      container.querySelectorAll('.inbox-item-pane-links > *'),
      (link) => ({
        label: link.textContent,
        href: link.getAttribute('href'),
      }),
    ),
  }
  await userClick('.inbox-item-merge button')
  await press('j')
  const confirming = {
    ...readScreen(),
    dialog: text('.pull-request-merge-confirm h2'),
  }
  await userClick('.confirm-dialog-confirm')
  const merging = readMergeControls()
  await succeed()
  const merged = readMergeControls()
  await publish([mergeSession(false), session('a', [1])])

  const screens = () => ({
    ready,
    confirming,
    merging,
    merged,
    next: {
      ...readScreen(),
      titleFocused: document.activeElement === element('.inbox-item-pane h2'),
    },
    operations,
  })
  expect(screens()).toEqual({
    ready: {
      ...mergeControls('Merge', '1 of 2'),
      links: [
        {
          label: 'Open PR ↗',
          href: 'https://github.com/example/service/pull/12',
        },
        { label: 'Open conversation ↗', href: null },
      ],
    },
    confirming: {
      ...itemScreen(mergeTitle, '1 of 2'),
      dialog: 'Merge this pull request?',
    },
    merging: mergeControls('Merging…', '1 of 2'),
    merged: mergeControls('✓ Merged', '1 of 2'),
    next: { ...itemScreen('Check a 1', '1 of 1'), titleFocused: true },
    operations: [mergeRequest('m')],
  })
})

it('retries a failed merge from the item', async () => {
  respondToOperation = failure
  await render([mergeSession()])
  await confirmMerge()
  const failed = {
    ...readMergeControls(),
    reason: element('.inbox-item-merge button').title,
  }
  const succeed = deferMerge()
  await userClick('.inbox-item-merge button')
  const retrying = readMergeControls()
  await succeed()

  const screens = () => ({
    failed,
    retrying,
    merged: readMergeControls(),
    operations,
  })
  expect(screens()).toEqual({
    failed: {
      ...mergeControls('Merge failedRetry', '1 of 1'),
      reason: 'Sample failure',
    },
    retrying: mergeControls('Merging…', '1 of 1'),
    merged: mergeControls('✓ Merged', '1 of 1'),
    operations: [mergeRequest('m'), mergeRequest('m')],
  })
})

it("shows a merge pressed in another session's conversation, then moves on", async () => {
  const succeed = deferMerge()
  await render([newestMergeSession(), otherMergingSession()])
  await mergeFromOtherConversation()
  const merging = readMergeControls()
  await succeed()
  const merged = readMergeControls()
  await publish([mergeSession(false), otherMergingSession()])

  const screens = () => ({
    merging,
    merged,
    next: readScreen(),
    operations,
  })
  expect(screens()).toEqual({
    merging: mergeControls('Merging…', '1 of 2'),
    merged: mergeControls('✓ Merged', '1 of 2'),
    next: itemScreen('Check p 1', '1 of 1'),
    operations: [readRequest('p'), mergeRequest('p')],
  })
})

it("opens the next item after retrying another session's failure here", async () => {
  respondToOperation = failure
  await render([newestMergeSession(), otherMergingSession()])
  await mergeFromOtherConversation()
  const failed = readMergeControls()
  const succeed = deferMerge()
  await userClick('.inbox-item-merge button')
  await succeed()
  await publish([mergeSession(false), otherMergingSession()])

  const screens = () => ({ failed, next: readScreen(), operations })
  expect(screens()).toEqual({
    failed: mergeControls('Merge failedRetry', '1 of 2'),
    next: itemScreen('Check p 1', '1 of 1'),
    // Sent from the session on screen, which unlike the other one still runs.
    operations: [readRequest('p'), mergeRequest('p'), mergeRequest('m')],
  })
})

function answerMerge(body: unknown) {
  respondToOperation = () => Promise.resolve(json(body))
}

it('stays on a queued merge until the pull request is merged', async () => {
  answerMerge({ result: 'enqueued', message: 'Added to the sample queue' })
  await render([newestMergeSession(), session('a', [1])])
  await confirmMerge()
  await publish([mergeSession(false), session('a', [1])])
  const queued = readMergeControls()
  await publish([mergeSession(false, { state: 'Merged' }), session('a', [1])])

  const screens = () => ({ queued, next: readScreen() })
  expect(screens()).toEqual({
    queued: mergeControls('Queued', null),
    next: itemScreen('Check a 1', '1 of 1'),
  })
})

it('opens the next item once an already merged pull request leaves', async () => {
  answerMerge({ result: 'alreadyMerged' })
  await render([newestMergeSession(), session('a', [1])])
  await confirmMerge()
  const merged = readMergeControls()
  await publish([mergeSession(false), session('a', [1])])

  const screens = () => ({ merged, next: readScreen() })
  expect(screens()).toEqual({
    merged: mergeControls('✓ Already merged', '1 of 2'),
    next: itemScreen('Check a 1', '1 of 1'),
  })
})

it('confirms a stale head retry in another conversation showing the pull request', async () => {
  respondToOperation = staleHead
  await render([newestMergeSession(), otherMergingSession()])
  await confirmMerge()
  await press('j')
  await click('Open conversation ↗')
  await clickElement(
    element('.async-action-toast-stack .async-action-controls button'),
  )

  const actual = () => ({
    conversation: text('.conversation-pane h1'),
    headSha: text('.pull-request-merge-head-sha'),
    operations,
  })
  expect(actual()).toEqual({
    conversation: 'Session p',
    headSha: 'sample-head',
    operations: [mergeRequest('m'), readRequest('p')],
  })
})

it.each([
  {
    name: 'of this item',
    headSha: 'sample-head',
    retry: async () => {
      await confirmMerge()
      await userClick('.inbox-item-merge button')
    },
    expectedOperations: [mergeRequest('m')],
  },
  {
    name: "started in another session's conversation",
    headSha: 'sample-head',
    retry: async () => {
      await mergeFromOtherConversation()
      await userClick('.inbox-item-merge button')
    },
    expectedOperations: [readRequest('p'), mergeRequest('p')],
  },
  {
    name: 'from its notification after the head moved',
    headSha: 'next-head',
    retry: async () => {
      await confirmMerge()
      await publish([newestMergeSession('next-head'), otherMergingSession()])
      await clickElement(
        element('.async-action-toast-stack .async-action-controls button'),
      )
    },
    expectedOperations: [mergeRequest('m')],
  },
])(
  'confirms the retry of a stale head failure $name in place',
  async ({ headSha, retry, expectedOperations }) => {
    respondToOperation = staleHead
    await render([newestMergeSession(), otherMergingSession()])
    await retry()

    const actual = () => ({
      ...readScreen(),
      headSha: text('.pull-request-merge-head-sha'),
      operations,
    })
    expect(actual()).toEqual({
      ...itemScreen(mergeTitle, '1 of 2'),
      headSha,
      operations: expectedOperations,
    })
  },
)

it.each([
  {
    name: 'the item',
    open: () => Promise.resolve(),
    leave: () => press('j'),
    retriedScreen: itemScreen(mergeTitle, null),
    leftScreen: itemScreen('Check a 1', '1 of 1'),
    passedScreen: itemScreen('Check a 1', '2 of 2'),
    expectedOperations: [mergeRequest('m')],
  },
  {
    name: 'the conversation',
    open: () => click('Open conversation ↗'),
    leave: () =>
      clickElement(
        element('.repository-nav .nav-row-button:has([title="Session a"])'),
      ),
    retriedScreen: conversationScreen('Session m'),
    leftScreen: conversationScreen('Session a'),
    passedScreen: conversationScreen('Session a'),
    expectedOperations: [mergeRequest('m'), readRequest('m')],
  },
])(
  'drops a notification retry on $name while the pull request cannot merge',
  async ({
    open,
    leave,
    retriedScreen,
    leftScreen,
    passedScreen,
    expectedOperations,
  }) => {
    respondToOperation = (path) =>
      path.endsWith('/read')
        ? Promise.resolve(new Response(null, { status: 204 }))
        : staleHead()
    await render([newestMergeSession(), session('a', [1])])
    await confirmMerge()
    await open()
    await publish([
      mergeSession(false, { headSha: 'next-head', ciState: 'InProgress' }),
      session('a', [1]),
    ])
    await clickElement(
      element('.async-action-toast-stack .async-action-controls button'),
    )
    const readRetry = () => ({
      ...readScreen(),
      dialog: text('.pull-request-merge-confirm h2'),
    })
    const retried = readRetry()
    await leave()
    const left = readRetry()
    await publish([newestMergeSession('next-head'), session('a', [1])])

    const screens = () => ({
      retried,
      left,
      passed: readRetry(),
      operations,
    })
    expect(screens()).toEqual({
      retried: { ...retriedScreen, dialog: null },
      left: { ...leftScreen, dialog: null },
      passed: { ...passedScreen, dialog: null },
      operations: expectedOperations,
    })
  },
)

it('opens the next item once the pull request is merged elsewhere', async () => {
  await render([newestMergeSession(), session('a', [1])])
  await publish([mergeSession(false, { state: 'Merged' }), session('a', [1])])

  expect(readScreen()).toEqual(itemScreen('Check a 1', '1 of 1'))
})

it.each([
  {
    name: 'now in conflict',
    after: () => mergeSession(false, { mergeable: 'CONFLICTING' }),
    merge: 'Conflicting with base branch',
  },
  {
    name: 'no longer of its session',
    after: () => ({ ...mergeSession(false), pullRequests: [] }),
    merge: null,
  },
])(
  'offers no merge for a kept item whose pull request is $name',
  async ({ after, merge }) => {
    await render([mergeSession()])
    await publish([after()])

    expect(readMergeControls()).toEqual(mergeControls(merge, null, null))
  },
)

describe('on a phone', () => {
  beforeEach(() => {
    vi.stubGlobal('matchMedia', nativeMatchMedia)
  })

  function readShell() {
    return {
      screen: element('.agent-watch-shell').dataset['mobileScreen'],
      item: text('.inbox-item-pane h2'),
    }
  }

  function readPhone() {
    return {
      url: window.location.search,
      ...readShell(),
      position: text(
        '.inbox-item-pane-header > span:not(.inbox-item-pane-moves)',
      ),
      conversation: text('.conversation-pane h1'),
    }
  }

  function phoneItem(id: string, position: string) {
    return {
      url: `?session=${id}&screen=item`,
      screen: 'item',
      item: `Check ${id} 1`,
      position,
      conversation: null,
    }
  }

  function phoneList(id: string) {
    return {
      url: `?session=${id}`,
      screen: 'inbox',
      item: null,
      position: null,
      conversation: null,
    }
  }

  async function popHistory(action: () => void) {
    await act(async () => {
      const popped = new Promise((resolve) => {
        window.addEventListener('popstate', resolve, { once: true })
      })
      action()
      await popped
    })
    await settle()
  }

  const backToInbox = () => {
    element('button[aria-label="Back to Inbox"]').click()
  }

  it('shows the refused draft when it is opened over the session info', async () => {
    await refuseSecondDraft('Create PR', () => clickRow('item'))
    await clickElement(element('.session-heading-info-button'))
    const sessionInfoShown = () =>
      container.querySelector('.session-info') !== null
    const shownBefore = sessionInfoShown()
    await openDraftFrom('.async-action-toast-stack')
    await draftTitleBox('My title')

    const actual = () => ({
      shownBefore,
      tab: selectedTab(),
      shownAfter: sessionInfoShown(),
    })
    expect(actual()).toEqual({
      shownBefore: true,
      tab: 'session-view-tab-review-document',
      shownAfter: false,
    })
  })

  it('goes back a screen at a time from a conversation opened from an item', async () => {
    await render([session('a', [1]), session('b', [1])])
    const list = readPhone()
    await clickRow('item')
    const first = readPhone()
    await clickElement(element('button[aria-label="Next item"]'))
    const second = readPhone()
    await click('Open conversation ↗')
    const conversation = readPhone()
    await popHistory(() => {
      element('.mobile-conversation-back').click()
    })
    const returned = readPhone()
    await popHistory(backToInbox)

    const screens = () => ({
      list,
      first,
      second,
      conversation,
      returned,
      last: readPhone(),
    })
    expect(screens()).toEqual({
      list: phoneList('a'),
      first: phoneItem('a', '1 of 2'),
      second: phoneItem('b', '2 of 2'),
      conversation: {
        url: '?session=b&screen=conversation',
        screen: 'conversation',
        item: null,
        position: null,
        conversation: 'Session b',
      },
      returned: phoneItem('b', '2 of 2'),
      last: phoneList('a'),
    })
  })

  it('replaces an item opened by its URL with the list on the back button', async () => {
    window.history.replaceState(null, '', '/?session=a&screen=item')
    await render([session('a', [1])])
    const opened = readPhone()
    const length = window.history.length
    await clickElement(element('button[aria-label="Back to Inbox"]'))

    const screens = () => ({
      opened,
      returned: readPhone(),
      addedEntries: window.history.length - length,
    })
    expect(screens()).toEqual({
      opened: phoneItem('a', '1 of 1'),
      returned: phoneList('a'),
      addedEntries: 0,
    })
  })

  it('shows the list for an item URL whose session no longer waits', async () => {
    window.history.replaceState(null, '', '/?session=a&screen=item')
    await render([session('a', [], 'in_progress'), session('b', [1])])

    expect(readPhone()).toEqual(phoneList('b'))
  })

  it('moves to the next item after an answer, then to the list', async () => {
    await render([session('a', [1]), session('b', [1])])
    await clickRow('item')
    await click('Mark done')
    await publish([session('a', [], 'in_progress'), session('b', [1])])
    const advanced = readPhone()
    await click('Mark done')
    await publish([
      session('a', [], 'in_progress'),
      session('b', [], 'in_progress'),
    ])

    const screens = () => ({ advanced, last: readShell() })
    expect(screens()).toEqual({
      advanced: phoneItem('b', '1 of 1'),
      last: { screen: 'inbox', item: null },
    })
  })

  it.each([
    {
      name: 'the next item',
      others: [session('b', [1])],
      left: { screen: 'item', item: 'Check b 1' },
    },
    {
      name: 'the list, after the last one',
      others: [],
      left: { screen: 'inbox', item: null },
    },
  ])(
    'moves from a settled item to $name on one press of Next item',
    async ({ others, left }) => {
      await render([session('a', [1]), ...others])
      await clickRow('item')
      await focus(replyField)
      await publish([session('a', [], 'in_progress'), ...others])
      await pointerClick('Next item')

      expect(readShell()).toEqual(left)
    },
  )

  // A tap as a finger makes it, which moves no focus when synthesized.
  async function tap(target: HTMLElement) {
    act(() => {
      target.dispatchEvent(
        new PointerEvent('pointerdown', {
          bubbles: true,
          pointerType: 'touch',
        }),
      )
      for (const type of ['mousedown', 'mouseup', 'click']) {
        target.dispatchEvent(
          new MouseEvent(type, { bubbles: true, cancelable: true }),
        )
      }
    })
    await settle()
  }

  it('does what a button tapped in a settled item does, then moves on', async () => {
    const writeText = vi
      .spyOn(navigator.clipboard, 'writeText')
      .mockResolvedValue()
    replyText = '```sh\necho reply\n```'
    await render([session('a', [1]), session('b', [1])])
    await clickRow('item')
    await focus(replyField)
    await publish([session('a', [], 'in_progress'), session('b', [1])])
    const typing = readShell()
    await tap(element('.inbox-item-pane-reply .syntax-code-block-copy-button'))

    const actual = () => ({
      typing,
      copied: writeText.mock.calls,
      left: readShell(),
    })
    expect(actual()).toEqual({
      typing: { screen: 'item', item: 'Check a 1' },
      copied: [['echo reply\n']],
      left: { screen: 'item', item: 'Check b 1' },
    })
    writeText.mockRestore()
  })

  it('returns to the list after merging the last item', async () => {
    respondToOperation = () => Promise.resolve(json({ result: 'merged' }))
    await render([mergeSession()])
    await clickRow('item')
    await confirmMerge()
    const merged = readShell()
    await publish([mergeSession(false)])

    const screens = () => ({ merged, left: readShell() })
    expect(screens()).toEqual({
      merged: { screen: 'item', item: mergeTitle },
      left: { screen: 'inbox', item: null },
    })
  })

  it('opens the conversation from a Later row', async () => {
    await render([mergeSession()])
    await clickElement(element('.later-collapsed-row'))
    await clickRow('session')

    expect(readShell()).toEqual({ screen: 'conversation', item: null })
  })

  it('keeps the error and one-tap buttons while a card comment is typed', async () => {
    respondToOperation = failure
    await render([session('a', [1])])
    await clickRow('item')
    act(() => {
      element('.inbox-item-pane .pending-card-body textarea').focus()
    })
    const done = Array.from(container.querySelectorAll('button')).find(
      (button) => button.textContent === 'Mark done',
    )
    if (done === undefined) throw new Error('Button not found: Mark done')
    const composer = getComputedStyle(
      element('.inbox-item-pane .conversation-composer'),
    ).display
    await act(async () => {
      await userEvent.click(done)
    })
    await settle()

    const actual = () => ({
      composer,
      sent: operations.length,
      error: text('.inbox-item-pane-footer .conversation-error[role="alert"]'),
    })
    expect(actual()).toEqual({
      composer: 'none',
      sent: 1,
      error: 'Sample failure',
    })
  })

  it('moves to the next item, not the first, when the session ends', async () => {
    await render([session('a', [1]), session('b', [1]), session('c', [1])])
    await clickRow('item')
    await clickElement(element('button[aria-label="Next item"]'))
    await publish([session('a', [1]), session('c', [1])])

    expect(readPhone()).toEqual(phoneItem('c', '2 of 2'))
  })

  it('indents a question card like the rest of the item', async () => {
    chatMessages = [
      {
        type: 'question',
        requestId: 'sample-request',
        questions: [
          {
            question: 'Which sample region?',
            choices: [{ label: 'East', description: 'The first region' }],
            multi_select: true,
            answer: null,
          },
        ],
      },
    ]
    await render([askingSession('sample-request')])
    await clickRow('item')

    const indents = () => ({
      heading: getComputedStyle(element('.chat-question-prompt h3')).marginLeft,
      hint: getComputedStyle(element('.chat-question-multi-select'))
        .paddingLeft,
      choice: getComputedStyle(element('.chat-question-choice-content'))
        .paddingLeft,
      description: getComputedStyle(
        element('.chat-question-choice-description'),
      ).paddingLeft,
    })
    expect(indents()).toEqual({
      heading: '14px',
      hint: '14px',
      choice: '14px',
      description: '14px',
    })
  })

  it('indents a permission card like the rest of the item', async () => {
    chatMessages = [
      {
        type: 'permission',
        requestId: 'sample-request',
        tool: 'Bash',
        description: 'Run the sample script',
      },
    ]
    await render([
      {
        ...session('a', []),
        kind: 'Approve',
        waitingItems: [
          {
            kind: 'Approve',
            since: '2020-01-01T00:00:00.000Z',
            title: 'Allow the sample script',
            requestId: 'sample-request',
          },
        ],
      },
    ])
    await clickRow('item')

    expect(
      getComputedStyle(element('.chat-permission-card > p')).paddingLeft,
    ).toBe('14px')
  })
})
