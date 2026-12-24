import { act } from 'react'
import { createRoot, type Root } from 'react-dom/client'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import { userEvent } from 'vitest/browser'

import { App } from '#App'
import type { Session, SessionsResponse } from '#types'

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
let respondToOperation: () => Promise<Response>
// What the next conversation read returns.
let cardSeqs: readonly number[]
let replyText: string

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

function json(body: unknown) {
  return new Response(JSON.stringify(body), {
    headers: { 'Content-Type': 'application/json' },
  })
}

function conversation(sessionId: string) {
  return {
    messages: [{ type: 'assistant', text: replyText }],
    pendingDescendantCards: cardSeqs.map((seq) => ({
      sessionId,
      sessionTitle: `Session ${sessionId}`,
      own: true,
      item: {
        type: 'todo',
        seq,
        title: `Check ${sessionId} ${String(seq)}`,
        detail: null,
        completed: false,
        resolution: null,
        comment: null,
        createdAt: '2020-01-01T00:00:00.000Z',
      },
    })),
    backgroundTasks: [],
    start: 0,
    total: 1,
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
  if (init?.method === 'POST') return respondToOperation()
  if (resource === 'messages') {
    return Promise.resolve(json(conversation(sessionId)))
  }
  if (resource === 'actions') {
    return Promise.resolve(
      json({
        message: true,
        answerQuestion: true,
        interrupt: false,
        openInTerminal: false,
        rewind: false,
      }),
    )
  }
  return new Promise<Response>(() => undefined)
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

function itemScreen(item: string, position: string | null) {
  return {
    item,
    position,
    selectedRow: position === null ? null : item,
    empty: null,
    conversation: null,
  }
}

async function click(label: string) {
  const button = Array.from(container.querySelectorAll('button')).find(
    (element) => element.textContent === label,
  )
  if (button === undefined) throw new Error(`Button not found: ${label}`)
  act(() => {
    button.click()
  })
  await settle()
}

async function press(key: string) {
  act(() => {
    window.dispatchEvent(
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

beforeEach(() => {
  vi.stubGlobal('IS_REACT_ACT_ENVIRONMENT', true)
  vi.stubGlobal('fetch', fetchMock)
  respondToOperation = () =>
    Promise.resolve(new Response(null, { status: 204 }))
  cardSeqs = [1, 2]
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

it('waits for the answer to succeed before leaving an item that already left the list', async () => {
  let succeed: () => void = () => undefined
  respondToOperation = () =>
    new Promise((resolve) => {
      succeed = () => {
        resolve(new Response(null, { status: 204 }))
      }
    })
  await render([session('a', [1]), session('b', [1])])
  await click('Mark done')
  await publish([session('a', [], 'in_progress'), session('b', [1])])
  const sending = readScreen()
  succeed()
  await settle()

  expect(sending).toEqual(itemScreen('Check a 1', null))
  expect(readScreen()).toEqual(itemScreen('Check b 1', '1 of 1'))
})

it('keeps the item when the answer fails', async () => {
  respondToOperation = () =>
    Promise.resolve(new Response(null, { status: 500 }))
  await render([session('a', [1]), session('b', [1])])
  await click('Mark done')
  await publish([session('a', [], 'in_progress'), session('b', [1])])

  expect(readScreen()).toEqual(itemScreen('Check a 1', null))
})

it('keeps an item that left for another reason until moving on from it', async () => {
  await render([session('a', [1]), session('b', [1])])
  await publish([session('a', [], 'in_progress'), session('b', [1])])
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
  act(() => {
    container.querySelector<HTMLButtonElement>('.view-switch-button')?.click()
  })
  await settle()

  expect(fromUrl).toEqual({
    item: null,
    position: null,
    selectedRow: null,
    empty: null,
    conversation: 'Session b',
  })
  expect(readScreen()).toEqual(itemScreen('Check a 1', '1 of 1'))
})

it('keeps a reply draft while moving between items', async () => {
  await render([session('a', [1]), session('b', [1])])
  await act(async () => {
    await userEvent.fill(replyBox(), 'Retry the sample job')
  })
  replyBox().blur()
  await press('j')
  const other = replyBox().value
  await press('k')

  expect(other).toEqual('')
  expect(replyBox().value).toEqual('Retry the sample job')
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

  const labels = Array.from(
    container.querySelectorAll('button'),
    (button) => button.textContent,
  )
  expect(labels.filter((label) => label === 'Mark done')).toEqual(['Mark done'])
  expect(text('.inbox-item-pane-reply p')).toBe('Second reply')
})
