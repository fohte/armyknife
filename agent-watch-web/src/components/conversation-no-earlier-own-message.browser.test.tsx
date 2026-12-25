import '#index.css'

import { act, type ComponentProps } from 'react'
import { createRoot, type Root } from 'react-dom/client'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'

import { ConversationPane } from '#components/conversation-pane'
import { ConversationPaneView } from '#components/conversation-pane-view'
import { ownEntries } from '#components/own-message-list'
import { sessionWaitingForCritReview } from '#components/pending-cards-fixtures.test'
import type { OwnMessageSource } from '#components/use-own-message-move'
import { SessionOperationProvider } from '#session-operation-context'
import type { ChatItem, Session } from '#types'

let container: HTMLDivElement
let root: Root | null = null
let session: Session
let sessionCount = 0

// The timeline keys rows by timestamp or text, so each message needs its own for
// a row to stay the same row when older ones are put before it.
function ownMessage(id: string, text: string, minute: number): ChatItem {
  const timestamp = new Date(2020, 0, 2, 11, minute).toISOString()
  return { type: 'user', id, text, timestamp }
}

function numberedReplies(from: number): ChatItem[] {
  return Array.from({ length: 20 }, (_, index) => ({
    type: 'assistant',
    text: `Sample reply ${String(from + index)}`,
  }))
}

const reply: ChatItem = { type: 'assistant', text: 'Sample reply' }
const replies = numberedReplies(1)
const first = ownMessage('first', 'First request', 30)
const second = ownMessage('second', 'Second request', 31)

beforeEach(() => {
  sessionCount += 1
  session = sessionWaitingForCritReview(
    `start-session-${String(sessionCount)}`,
    { isWaitingForCritReview: false },
  )
  vi.stubGlobal('IS_REACT_ACT_ENVIRONMENT', true)
  vi.stubGlobal(
    'fetch',
    vi.fn(() => Promise.resolve(new Response('{}'))),
  )
  container = document.createElement('div')
  container.style.cssText =
    'display:flex;flex-direction:column;width:390px;height:600px'
  document.body.append(container)
})

afterEach(() => {
  act(() => root?.unmount())
  root = null
  container.remove()
  window.localStorage.clear()
  vi.restoreAllMocks()
  vi.unstubAllGlobals()
})

async function nextFrames() {
  await act(async () => {
    await new Promise((resolve) => {
      window.requestAnimationFrame(() => window.requestAnimationFrame(resolve))
    })
  })
}

function source(
  messages: readonly ChatItem[],
  overrides: Partial<OwnMessageSource> = {},
): OwnMessageSource {
  const entries = ownEntries([...messages], 0, 0)
  return {
    sessionId: session.id,
    head: 0,
    prefix: [],
    latest: entries,
    complete: true,
    gap: null,
    read: () => ({ entries, complete: true, gap: null }),
    load: () => Promise.resolve(null),
    open: () => undefined,
    cancel: () => undefined,
    opening: false,
    linkOpening: false,
    interruptions: { current: 0 },
    setError: () => undefined,
    ...overrides,
  }
}

async function render(
  messages: readonly ChatItem[],
  overrides: Partial<ComponentProps<typeof ConversationPaneView>> = {},
) {
  root ??= createRoot(container)
  act(() => {
    root?.render(
      <ConversationPaneView
        session={session}
        sessions={[session]}
        messages={messages}
        ownMessageSource={source(messages)}
        actions={{
          message: true,
          answerQuestion: true,
          permission: { approve: true, reject: true },
          interrupt: true,
          openInTerminal: true,
          rewind: false,
        }}
        loading={false}
        error={null}
        onAction={() => Promise.resolve(true)}
        onSelectSession={() => undefined}
        {...overrides}
      />,
    )
  })
  await nextFrames()
}

function find(selector: string): HTMLElement {
  const element = container.querySelector<HTMLElement>(selector)
  if (element === null) throw new Error(`Missing element: ${selector}`)
  return element
}

// A dip is the only animation of the conversation itself.
function dips() {
  return find('.conversation-scroll').getAnimations()
}

function press(key: 'ArrowUp' | 'ArrowDown', repeat = false) {
  const event = new KeyboardEvent('keydown', {
    key,
    repeat,
    altKey: true,
    bubbles: true,
    cancelable: true,
  })
  act(() => {
    window.dispatchEvent(event)
  })
  return { prevented: event.defaultPrevented, dips: dips().length }
}

function preferReducedMotion() {
  const matchMedia = window.matchMedia.bind(window)
  vi.spyOn(window, 'matchMedia').mockImplementation((query) => {
    const list = matchMedia(query)
    if (query === '(prefers-reduced-motion: reduce)') {
      Object.defineProperty(list, 'matches', { value: true })
    }
    return list
  })
}

it.each([
  {
    name: 'dips on Alt-ArrowUp at the oldest own message',
    messages: [first, reply],
    key: 'ArrowUp' as const,
    reducedMotion: false,
    expected: { prevented: true, dips: 1 },
  },
  {
    name: 'dips on Alt-ArrowUp without any own message',
    messages: [reply],
    key: 'ArrowUp' as const,
    reducedMotion: false,
    expected: { prevented: true, dips: 1 },
  },
  {
    name: 'holds still with reduced motion',
    messages: [first, reply],
    key: 'ArrowUp' as const,
    reducedMotion: true,
    expected: { prevented: true, dips: 0 },
  },
  {
    name: 'leaves Alt-ArrowDown without a later message to the browser',
    messages: [first, reply],
    key: 'ArrowDown' as const,
    reducedMotion: false,
    expected: { prevented: false, dips: 0 },
  },
])('$name', async ({ messages, key, reducedMotion, expected }) => {
  await render(messages)
  if (reducedMotion) preferReducedMotion()

  expect(press(key)).toEqual(expected)
})

it('dips once when a held key runs out of messages', async () => {
  await render([first, ...replies])
  const moved = press('ArrowUp')
  await nextFrames()

  const ranOut = press('ArrowUp', true)
  for (const dip of dips()) dip.cancel()
  const stillHeld = press('ArrowUp', true)
  const pressedAgain = press('ArrowUp')

  const actual = () => ({ moved, ranOut, stillHeld, pressedAgain })
  expect(actual()).toEqual({
    moved: { prevented: true, dips: 0 },
    ranOut: { prevented: true, dips: 1 },
    stillHeld: { prevented: true, dips: 0 },
    pressedAgain: { prevented: true, dips: 1 },
  })
})

it('dips 28px in 120 ms without scrolling the conversation', async () => {
  await render([first, ...replies])
  // The first press leads to the only own message.
  press('ArrowUp')
  await nextFrames()
  const scroll = find('.conversation-scroll')
  const scrollTop = scroll.scrollTop

  press('ArrowUp')
  const dip = dips()[0]
  dip?.pause()
  if (dip !== undefined) dip.currentTime = 120
  const lowest = getComputedStyle(scroll)
  const atLowest = {
    transform: lowest.transform,
    clipPath: lowest.clipPath,
  }
  act(() => {
    dip?.finish()
  })

  const actual = () => ({
    atLowest,
    transform: getComputedStyle(scroll).transform,
    scrolled: scroll.scrollTop - scrollTop,
  })
  expect(actual()).toEqual({
    atLowest: {
      transform: 'matrix(1, 0, 0, 1, 0, 28)',
      clipPath: 'inset(0px 0px 28px)',
    },
    transform: 'none',
    scrolled: 0,
  })
})

it('starts the dip over when pressed again', async () => {
  await render([first, reply])
  press('ArrowUp')
  for (const dip of dips()) dip.currentTime = 200
  press('ArrowUp')

  expect(dips().map((dip) => dip.currentTime)).toEqual([0])
})

it('ends the dip when a move follows it', async () => {
  await render([first, reply, second])
  const before = press('ArrowUp')
  const after = press('ArrowDown')

  const actual = () => ({ before, after })
  expect(actual()).toEqual({
    before: { prevented: true, dips: 1 },
    after: { prevented: true, dips: 0 },
  })
})

it('ends the dip when a message arrives during it', async () => {
  await render([first, reply])
  press('ArrowUp')
  await render([first, reply, reply])

  expect(dips()).toEqual([])
})

it('ends the dip on a scroll, so a later update leaves the read row in place', async () => {
  const rows = [...replies, ...numberedReplies(21)]
  await render([first, ...rows])
  // The first press leads to the only own message.
  press('ArrowUp')
  await nextFrames()
  press('ArrowUp')
  for (const dip of dips()) {
    dip.pause()
    dip.currentTime = 120
  }
  const scroll = find('.conversation-scroll')
  // Native scroll anchoring would hold the row on its own.
  scroll.style.overflowAnchor = 'none'
  act(() => {
    scroll.scrollTop = 300
    scroll.dispatchEvent(new Event('scroll'))
  })
  const dipping = dips().length
  const row = container.querySelectorAll('.chat-assistant-message')[15]
  if (row === undefined) throw new Error('Missing row')
  // Against the conversation, which a dip moves along with the row.
  const top = () =>
    row.getBoundingClientRect().top - scroll.getBoundingClientRect().top
  const before = top()

  await render([
    first,
    { type: 'assistant', text: 'Sample late reply' },
    ...rows,
  ])

  const actual = () => ({ dipping, moved: Math.trunc(top() - before) || 0 })
  expect(actual()).toEqual({ dipping: 0, moved: 0 })
})

it('keeps dipping through a render that leaves the conversation as it was', async () => {
  await render([first, reply])
  press('ArrowUp')
  await render([first, reply])

  expect(dips().length).toEqual(1)
})

it('dips once the list the pane loads shows nothing earlier', async () => {
  let answer: () => void = () => undefined
  vi.stubGlobal(
    'fetch',
    vi.fn((input: RequestInfo | URL) => {
      const url = input instanceof Request ? input.url : String(input)
      if (url.includes('/own-messages?')) {
        return new Promise<Response>((resolve) => {
          answer = () => {
            resolve(new Response(JSON.stringify({ count: 0, messages: [] })))
          }
        })
      }
      const body = url.includes('/messages?')
        ? {
            messages: replies,
            backgroundTasks: [],
            epoch: 'sample-epoch',
            start: 1,
            total: replies.length + 1,
            newerCount: 0,
            hasUnansweredProposal: false,
            activeQuestionIndex: null,
          }
        : {}
      return Promise.resolve(new Response(JSON.stringify(body)))
    }),
  )
  root = createRoot(container)
  act(() => {
    root?.render(
      <SessionOperationProvider>
        <ConversationPane
          session={session}
          refreshKey={0}
          sessionTreeRefreshKey={0}
          onSelectSession={() => undefined}
        />
      </SessionOperationProvider>,
    )
  })
  for (let frame = 0; frame < 100; frame += 1) {
    await nextFrames()
    if (container.querySelector('.chat-assistant-message') !== null) break
  }
  // The scroll event of following the latest message would end the dip.
  await nextFrames()

  const waiting = press('ArrowUp')
  await act(async () => {
    answer()
    await Promise.resolve()
  })
  await nextFrames()

  const actual = () => ({ waiting, answered: dips().length })
  expect(actual()).toEqual({
    waiting: { prevented: true, dips: 0 },
    answered: 1,
  })
})

it('does not dip from the up arrow of the band', async () => {
  const messages = [first, ...replies]
  const entries = ownEntries(messages, 0, 0)
  // The arrow stays enabled while the list cannot tell.
  let complete = false
  const load = vi.fn(() => {
    complete = true
    return Promise.resolve(null)
  })
  await render(messages, {
    ownMessageSource: source(messages, {
      complete: false,
      read: () => ({ entries, complete, gap: null }),
      load,
    }),
  })

  await act(async () => {
    find('[aria-label="Previous message of mine"]').click()
    await Promise.resolve()
  })

  const actual = () => ({ loads: load.mock.calls.length, dips: dips().length })
  expect(actual()).toEqual({ loads: 1, dips: 0 })
})

it.each([
  {
    name: 'marks the start of a linked window loaded from the first message',
    windowStart: 0,
    windowLength: 2,
    expected: 'Start of session',
  },
  {
    name: 'leaves a linked window that dropped its front unmarked',
    windowStart: 1,
    windowLength: 2,
    expected: null,
  },
  {
    name: 'leaves a full linked window unmarked',
    windowStart: 0,
    windowLength: 300,
    expected: null,
  },
])('$name', async ({ windowStart, windowLength, expected }) => {
  await render([reply], {
    linkedWindow: true,
    linkedWindowMessages: Array.from({ length: windowLength }, () => reply),
    linkedWindowStart: windowStart,
    latestStart: 1000,
    newerStart: 1000,
  })

  expect(
    container.querySelector('.conversation-session-start')?.textContent ?? null,
  ).toEqual(expected)
})

it.each([
  {
    name: 'dips once the list shows nothing earlier',
    presses: 1,
    cancelled: false,
  },
  {
    name: 'dips once for all the presses made while the list loads',
    presses: 3,
    cancelled: false,
  },
  {
    name: 'does not dip after the wait was given up',
    presses: 1,
    cancelled: true,
  },
])('$name', async ({ presses, cancelled }) => {
  let complete = false
  let answer: (error: null) => void = () => undefined
  const interruptions = { current: 0 }
  await render([reply], {
    ownMessageSource: source([reply], {
      read: () => ({ entries: [], complete, gap: null }),
      load: () =>
        new Promise((resolve) => {
          answer = resolve
        }),
      interruptions,
    }),
  })
  // Counts dips started, as a new one replaces the one running.
  const animate = vi.spyOn(find('.conversation-scroll'), 'animate')

  const waiting = Array.from({ length: presses }, () => press('ArrowUp'))
  if (cancelled) interruptions.current += 1
  complete = true
  await act(async () => {
    answer(null)
    await Promise.resolve()
  })

  const actual = () => ({ waiting, answered: animate.mock.calls.length })
  expect(actual()).toEqual({
    waiting: Array.from({ length: presses }, () => ({
      prevented: true,
      dips: 0,
    })),
    answered: cancelled ? 0 : 1,
  })
})

it('does not dip when a press made while the list loads leads somewhere', async () => {
  const messages = [first, reply, second]
  const entries = ownEntries(messages, 0, 0)
  let complete = false
  let answer: (error: null) => void = () => undefined
  await render(messages, {
    ownMessageSource: source(messages, {
      read: () => ({ entries, complete, gap: null }),
      load: () =>
        new Promise((resolve) => {
          answer = resolve
        }),
    }),
  })
  const animate = vi.spyOn(find('.conversation-scroll'), 'animate')

  press('ArrowUp')
  press('ArrowDown')
  complete = true
  await act(async () => {
    answer(null)
    await Promise.resolve()
  })

  const actual = () => ({
    dips: animate.mock.calls.length,
    movedTo: find('[data-own-message-highlighted]').dataset['messageId'],
  })
  expect(actual()).toEqual({ dips: 0, movedTo: 'second' })
})

it('does not dip for a press made while a message is opening', async () => {
  // The only own message is not on the page, so the first press opens it.
  const ownSource = source([first], {
    open: () => {
      ownSource.opening = true
    },
  })
  await render([reply], { ownMessageSource: ownSource })

  const opened = press('ArrowUp')
  const pressedAgain = press('ArrowUp')

  const actual = () => ({ opened, pressedAgain })
  expect(actual()).toEqual({
    opened: { prevented: true, dips: 0 },
    pressedAgain: { prevented: true, dips: 0 },
  })
})

it('keeps the reading position when an older page reaches the start', async () => {
  const older = [first, ...replies]
  const latest = [second, ...numberedReplies(21)]
  await render(latest, { start: older.length })
  act(() => {
    find('.conversation-scroll').scrollTop = 0
  })
  await nextFrames()
  const top = () =>
    find('[data-message-id="second"]').getBoundingClientRect().top
  const start = () =>
    container.querySelector('.conversation-session-start')?.textContent ?? null
  const before = { top: top(), start: start() }
  act(() => {
    find('.conversation-load-older').click()
  })
  await render(latest, { start: older.length, loadingOlder: true })
  await render([...older, ...latest], { start: 0 })

  // scrollTop snaps to whole pixels while rows have fractional heights, so
  // less than a pixel of difference is left. `|| 0` turns -0 into 0.
  const actual = () => ({
    start: [before.start, start()],
    moved: Math.trunc(top() - before.top) || 0,
  })
  expect(actual()).toEqual({ start: [null, 'Start of session'], moved: 0 })
})
