import '#index.css'

import { act, type ComponentProps } from 'react'
import { createRoot, type Root } from 'react-dom/client'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'

import { ConversationPaneView } from '#components/conversation-pane-view'
import { ownEntries, type OwnMessageEntry } from '#components/own-message-list'
import { sessionWaitingForCritReview } from '#components/pending-cards-fixtures.test'
import type { OwnMessageSource } from '#components/use-own-message-move'
import type { ChatItem, Session } from '#types'

let container: HTMLDivElement
let root: Root | null = null

// Drafts stay in memory past a test, keyed by the session.
let session: Session
let sessionCount = 0

const timestamp = new Date(2020, 0, 2, 11, 30).toISOString()

function ownMessage(id: string, text: string): ChatItem {
  return { type: 'user', id, text, timestamp }
}

const replies = Array.from({ length: 20 }, (_, index): ChatItem => ({
  type: 'assistant',
  text: `Sample reply ${String(index)}`,
}))

const messages: ChatItem[] = [
  ownMessage('first', 'First request'),
  ...replies,
  ownMessage('second', 'Second request'),
  ...replies,
]

function entry(index: number, date: string | undefined = timestamp) {
  return {
    id: `entry-${String(index)}`,
    index,
    timestamp: date,
    text: `Request ${String(index)}`,
  }
}

// Positions 10 to 60, the one at 30 without a date. `messages` follow at 100.
const prefix: OwnMessageEntry[] = [
  entry(10),
  entry(20),
  { id: 'entry-30', index: 30, text: 'Request 30' },
  entry(40),
  entry(50),
  entry(60),
]

beforeEach(() => {
  sessionCount += 1
  session = sessionWaitingForCritReview(
    `ticks-session-${String(sessionCount)}`,
    { isWaitingForCritReview: false },
  )
  vi.stubGlobal('IS_REACT_ACT_ENVIRONMENT', true)
  vi.stubGlobal(
    'fetch',
    vi.fn(() => Promise.resolve(new Response('{}'))),
  )
  container = document.createElement('div')
  container.style.cssText =
    'display:flex;flex-direction:column;width:800px;height:600px'
  document.body.append(container)
  // Synthetic events have no active pointer to capture.
  vi.spyOn(Element.prototype, 'setPointerCapture').mockImplementation(
    () => undefined,
  )
})

afterEach(() => {
  act(() => root?.unmount())
  root = null
  container.remove()
  window.localStorage.clear()
  vi.useRealTimers()
  vi.restoreAllMocks()
  vi.unstubAllGlobals()
})

async function nextFrames() {
  // A scroll or a change of size is heard in one frame and measured in the next.
  for (let frame = 0; frame < 4; frame += 1) {
    await act(async () => {
      await new Promise((resolve) => window.requestAnimationFrame(resolve))
    })
  }
}

// The list of a conversation whose latest side starts at `head`.
function listSource(
  shown: readonly ChatItem[],
  overrides: Partial<OwnMessageSource> = {},
): OwnMessageSource {
  const head = overrides.head ?? 100
  const before = overrides.prefix ?? prefix
  const latest = ownEntries([...shown], head, 0)
  return {
    sessionId: session.id,
    head,
    prefix: before,
    latest,
    complete: true,
    gap: null,
    read: () => ({
      entries: [...before, ...latest],
      complete: true,
      gap: null,
    }),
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

type Overrides = Omit<
  Partial<ComponentProps<typeof ConversationPaneView>>,
  'ownMessageSource'
> & {
  // null leaves the view without a list.
  ownMessageSource?: OwnMessageSource | null
}

async function render({ ownMessageSource, ...overrides }: Overrides = {}) {
  root ??= createRoot(container)
  act(() => {
    root?.render(
      <ConversationPaneView
        session={session}
        sessions={[session]}
        messages={messages}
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
        {...(ownMessageSource === null
          ? {}
          : {
              ownMessageSource:
                ownMessageSource ?? listSource(overrides.messages ?? messages),
            })}
        {...overrides}
      />,
    )
  })
  await nextFrames()
}

// A linked window, with messages not loaded yet before the latest side.
const latestAfterGap: ChatItem[] = [
  ownMessage('second', 'Second request'),
  ...replies,
]
const linkedView = {
  messages: latestAfterGap,
  latestStart: 100,
  linkedWindow: true,
  linkedWindowMessages: [ownMessage('first', 'First request'), ...replies],
  linkedWindowStart: 0,
  newerStart: 21,
}
function linkedSource(shown: readonly ChatItem[] = latestAfterGap) {
  return listSource(shown, {
    prefix: [{ id: 'first', index: 30, timestamp, text: 'First request' }],
    gap: { first: 50, end: 100, start: 30 },
  })
}

function find(selector: string): HTMLElement {
  const element = container.querySelector<HTMLElement>(selector)
  if (element === null) throw new Error(`Missing element: ${selector}`)
  return element
}

const box = (selector: string) => find(selector).getBoundingClientRect()

// Puts the top of the element `below` pixels under the top of the conversation.
async function scrollTo(selector: string, below = 0) {
  const scroll = find('.conversation-scroll')
  act(() => {
    scroll.scrollTop +=
      box(selector).top - scroll.getBoundingClientRect().top - below
  })
  await nextFrames()
}

async function scrollToEdge(top: number) {
  act(() => {
    find('.conversation-scroll').scrollTop = top
  })
  await nextFrames()
}

// The position at the top of the shade of the part on the screen.
function viewFrom(count: number) {
  const rail = box('.own-message-ticks')
  const view = box('.own-message-ticks-view')
  return Math.round(((view.top - rail.top) / rail.height) * count)
}

// Rounded without a sign, as -0 does not equal 0.
const gapBetween = (a: number, b: number) => Math.abs(Math.round(a - b))

const viewBottomGap = () =>
  gapBetween(
    box('.own-message-ticks').bottom,
    box('.own-message-ticks-view').bottom,
  )

function pointAt(position: number, count = 142) {
  const rail = box('.own-message-ticks')
  act(() => {
    find('.own-message-ticks').dispatchEvent(
      new PointerEvent('pointermove', {
        bubbles: true,
        clientX: rail.left + 10,
        clientY: rail.top + (rail.height * position) / count,
      }),
    )
  })
}

function leave() {
  act(() => {
    find('.own-message-ticks').dispatchEvent(
      new PointerEvent('pointerout', {
        bubbles: true,
        relatedTarget: document.body,
      }),
    )
  })
}

function press() {
  act(() => {
    find('.own-message-ticks').click()
  })
}

function pressAlt(key: 'ArrowUp' | 'ArrowDown') {
  act(() => {
    window.dispatchEvent(new KeyboardEvent('keydown', { key, altKey: true }))
  })
}

// The rows of the tooltip, the bright one marked.
function rows() {
  return Array.from(
    container.querySelectorAll<HTMLElement>('.own-message-ticks-row'),
    (row) =>
      `${row.dataset['bright'] === 'true' ? '* ' : ''}${Array.from(row.children, (part) => part.textContent).join(' | ')}`,
  )
}

function highlighted() {
  return Array.from(
    container.querySelectorAll<HTMLElement>('[data-own-message-highlighted]'),
    (element) => element.dataset['ownMessageFirstLine'],
  )
}

it('puts a tick at the position of each message, loaded or not', async () => {
  await render()
  const rail = box('.own-message-ticks')
  const svg = box('.own-message-ticks svg')
  // The position a line of the screen stands for, under the offset of 1px.
  const positionOf = (y: number) =>
    Math.round(((y - rail.top - 1) / rail.height) * 142)

  const actual = () => ({
    viewBox: find('.own-message-ticks svg').getAttribute('viewBox'),
    paths: Array.from(
      container.querySelectorAll('.own-message-ticks path'),
      (path) => path.getAttribute('d'),
    ),
    // The first and the last tick of each path, where they are drawn.
    drawn: Array.from(
      container.querySelectorAll('.own-message-ticks path'),
      (path) => {
        const { top, bottom } = path.getBoundingClientRect()
        return [positionOf(top), positionOf(bottom)]
      },
    ),
    offset: gapBetween(svg.top, rail.top),
    heightDifference: gapBetween(svg.height, rail.height),
    // Nothing lies over the ticks.
    hit: Boolean(
      document
        .elementFromPoint(rail.left + 10, rail.top + rail.height / 2)
        ?.closest('.own-message-ticks'),
    ),
  })
  expect(actual()).toEqual({
    viewBox: '0 0 10 142',
    paths: [
      'M0 10h10M0 20h10M0 30h10M0 40h10M0 50h10M0 60h10',
      'M0 100h10M0 121h10',
    ],
    drawn: [
      [10, 60],
      [100, 121],
    ],
    offset: 1,
    heightDifference: 0,
    hit: true,
  })
})

it('stays in front of the placeholder shown while a message opens', async () => {
  await render({
    ownMessageSource: listSource(messages, { opening: true }),
  })
  const rail = box('.own-message-ticks')
  // Hit testing skips the placeholder otherwise, whatever the stacking order.
  find('.own-message-loading').style.pointerEvents = 'auto'

  const actual = () => ({
    hit: Boolean(
      document
        .elementFromPoint(rail.left + 10, rail.top + 2)
        ?.closest('.own-message-ticks'),
    ),
  })
  expect(actual()).toEqual({ hit: true })
})

it('shades the part on the screen among the whole conversation', async () => {
  await render()
  await scrollToEdge(find('.conversation-scroll').scrollHeight)
  const atLatest = viewBottomGap()
  await scrollTo('[data-message-id="second"]')
  const atSecond = viewFrom(142)
  await scrollToEdge(0)
  const atTop = viewFrom(142)

  const actual = () => ({ atLatest, atSecond, atTop })
  expect(actual()).toEqual({ atLatest: 0, atSecond: 121, atTop: 100 })
})

it('shades the right part around a gap of a linked window', async () => {
  await render({ ...linkedView, ownMessageSource: linkedSource() })
  await scrollToEdge(0)
  const atTop = viewFrom(121)
  await scrollTo('.conversation-message-gap')
  const atGap = viewFrom(121)
  await scrollTo(
    '.conversation-message-gap',
    -box('.conversation-message-gap').height / 2,
  )
  const inGap = viewFrom(121)
  await scrollTo('[data-message-id="second"]')
  const afterGap = viewFrom(121)

  const actual = () => ({ atTop, atGap, inGap, afterGap })
  expect(actual()).toEqual({ atTop: 30, atGap: 50, inGap: 75, afterGap: 100 })
})

it('keeps the shade inside with a window estimated to start too early', async () => {
  await render({
    ...linkedView,
    ownMessageSource: listSource(latestAfterGap, {
      prefix: [],
      gap: { first: 50, end: 100, start: -20 },
    }),
  })
  await scrollToEdge(0)

  expect(viewFrom(121)).toBe(0)
})

it('keeps the shade tall enough to see in a long conversation', async () => {
  await render({
    ownMessageSource: listSource(messages, { head: 100_000, prefix: [] }),
  })
  await scrollToEdge(find('.conversation-scroll').scrollHeight)

  const actual = () => ({
    height: Math.round(box('.own-message-ticks-view').height),
    bottomGap: viewBottomGap(),
  })
  expect(actual()).toEqual({ height: 8, bottomGap: 0 })
})

it('places the shade by a message added after the first measure', async () => {
  // One item much taller than the others, so that heights and positions differ.
  const tall: ChatItem = {
    type: 'assistant',
    text: Array.from({ length: 60 }, () => 'Sample line').join('\n\n'),
  }
  const shown = [
    ...messages,
    tall,
    ownMessage('third', 'Third request'),
    ...replies,
  ]
  await render()
  await render({ messages: shown })
  await scrollTo('[data-message-id="third"]')

  expect(viewFrom(164)).toBe(143)
})

const short = [ownMessage('first', 'First request')]

it.each([
  { name: 'shows on a long conversation', props: () => ({}), shown: true },
  {
    name: 'hides without a list of your messages',
    props: () => ({ ownMessageSource: null }),
    shown: false,
  },
  {
    name: 'hides while the list is not complete',
    props: () => ({
      ownMessageSource: listSource(messages, { complete: false }),
    }),
    shown: false,
  },
  {
    name: 'hides when the whole conversation fits on the screen',
    props: () => ({
      messages: short,
      ownMessageSource: listSource(short, { head: 0, prefix: [] }),
    }),
    shown: false,
  },
  {
    name: 'shows a short screen with older messages not loaded',
    props: () => ({ messages: short }),
    shown: true,
  },
  {
    name: 'shows a short screen with a gap',
    props: () => ({
      ...linkedView,
      messages: short,
      linkedWindowMessages: [ownMessage('older', 'Older request')],
      newerStart: 1,
      ownMessageSource: listSource(short, {
        head: 100,
        prefix: [],
        gap: { first: 1, end: 100, start: 0 },
      }),
    }),
    shown: true,
  },
])('$name', async ({ props, shown }) => {
  // `props` is a function as the session is made before each test.
  await render(props())

  expect(container.querySelector('.own-message-ticks') !== null).toBe(shown)
})

it('shows once the list has loaded, without a scroll', async () => {
  await render({
    ownMessageSource: listSource(messages, { complete: false }),
  })
  const loading = container.querySelector('.own-message-ticks') !== null
  await render()

  const actual = () => ({
    loading,
    loaded: container.querySelector('.own-message-ticks') !== null,
  })
  expect(actual()).toEqual({ loading: false, loaded: true })
})

it('shows only the part on the screen without a message of yours', async () => {
  const open = vi.fn()
  await render({
    messages: replies,
    ownMessageSource: listSource(replies, { prefix: [], open }),
  })
  pointAt(110, 120)
  press()

  const actual = () => ({
    view: container.querySelector('.own-message-ticks-view') !== null,
    rows: rows(),
    opened: open.mock.calls,
    highlighted: highlighted(),
  })
  expect(actual()).toEqual({
    view: true,
    rows: [],
    opened: [],
    highlighted: [],
  })
})

it.each([
  {
    name: 'lists the nearest message with two on each side',
    position: 41,
    expected: [
      '01-02 11:30 | Request 20',
      'Request 30',
      '* 01-02 11:30 | Request 40',
      '01-02 11:30 | Request 50',
      '01-02 11:30 | Request 60',
    ],
  },
  {
    name: 'lists fewer rows at the top',
    position: 0,
    expected: [
      '* 01-02 11:30 | Request 10',
      '01-02 11:30 | Request 20',
      'Request 30',
    ],
  },
  {
    name: 'lists fewer rows at the bottom',
    position: 142,
    expected: [
      '01-02 11:30 | Request 60',
      '01-02 11:30 | First request',
      '* 01-02 11:30 | Second request',
    ],
  },
])('$name until the pointer leaves', async ({ position, expected }) => {
  await render()
  pointAt(position)
  const pointed = rows()
  leave()

  const actual = () => ({ pointed, left: rows() })
  expect(actual()).toEqual({ pointed: expected, left: [] })
})

it('levels the bright row with its tick within the conversation', async () => {
  // The latest message is the last one, at position 140 of 141.
  const shown = [...replies, ...replies, ownMessage('last', 'Last request')]
  await render({
    messages: shown,
    ownMessageSource: listSource(shown, {
      prefix: [1, 2, 3, 4, 5, 70].map((index) => entry(index)),
    }),
  })
  const tooltip = () => box('.own-message-ticks-tooltip')
  const area = () => box('.conversation-timeline-area')
  pointAt(3, 141)
  const fromTop = gapBetween(tooltip().top, area().top)
  pointAt(70, 141)
  const row = box('.own-message-ticks-row[data-bright]')
  const tick = box('.own-message-ticks-bright')
  const level =
    gapBetween(row.top + row.height / 2, tick.top + tick.height / 2) <= 1
  pointAt(140, 141)
  const fromBottom = gapBetween(area().bottom, tooltip().bottom)

  const actual = () => ({ fromTop, level, fromBottom })
  expect(actual()).toEqual({ fromTop: 0, level: true, fromBottom: 0 })
})

it.each([
  {
    name: 'moves to a loaded message',
    position: 121,
    source: {},
    expected: { highlighted: ['Second request'], opened: [], cancelled: 0 },
  },
  {
    name: 'opens a message not loaded yet',
    position: 10,
    source: {},
    expected: { highlighted: [], opened: [['entry-10']], cancelled: 0 },
  },
  {
    name: 'gives up a move that has not finished',
    position: 121,
    source: { opening: true },
    expected: { highlighted: ['Second request'], opened: [], cancelled: 1 },
  },
  {
    name: 'does not move while a link from outside is opening',
    position: 121,
    source: { linkOpening: true },
    expected: { highlighted: [], opened: [], cancelled: 0 },
  },
])('$name on a press', async ({ position, source, expected }) => {
  const open = vi.fn()
  const cancel = vi.fn()
  await render({
    ownMessageSource: listSource(messages, { ...source, open, cancel }),
  })
  pointAt(position)
  press()

  const actual = () => ({
    highlighted: highlighted(),
    opened: open.mock.calls,
    cancelled: cancel.mock.calls.length,
  })
  expect(actual()).toEqual(expected)
})

it('moves to the message tapped without hovering', async () => {
  await render()
  const rail = box('.own-message-ticks')
  act(() => {
    find('.own-message-ticks').dispatchEvent(
      new MouseEvent('click', {
        bubbles: true,
        clientX: rail.left + 10,
        clientY: rail.top + (rail.height * 121) / 142,
      }),
    )
  })

  expect(highlighted()).toEqual(['Second request'])
})

it('moves to a queued message while a linked window is open', async () => {
  const latest: ChatItem[] = [
    {
      type: 'queued_user',
      content: [{ type: 'text', text: 'Queued request' }],
    },
    ...replies,
  ]
  await render({
    ...linkedView,
    messages: latest,
    ownMessageSource: linkedSource(latest),
  })
  pointAt(100, 121)
  press()

  expect(highlighted()).toEqual(['Queued request'])
})

it('counts Alt-Arrow moves from the message pressed', async () => {
  // All of yours end the conversation, so they stay on the screen after the move
  // and it does not start from the first.
  const shown = [
    ...replies,
    ownMessage('first', 'First request'),
    ownMessage('second', 'Second request'),
    ownMessage('third', 'Third request'),
  ]
  await render({
    messages: shown,
    ownMessageSource: listSource(shown, { head: 0, prefix: [] }),
  })
  pointAt(21, shown.length)
  press()
  const pressed = highlighted()
  pressAlt('ArrowDown')
  const down = highlighted()
  pressAlt('ArrowUp')

  const actual = () => ({ pressed, down, up: highlighted() })
  expect(actual()).toEqual({
    pressed: ['Second request'],
    down: ['Third request'],
    up: ['Second request'],
  })
})

// Entries at `from` onwards that tell how many of them have been read.
function countedEntries(from: number, length: number) {
  const read = new Set<number>()
  const entries = Array.from({ length }, (_, i): OwnMessageEntry => ({
    id: `counted-${String(from + i)}`,
    text: `Request ${String(from + i)}`,
    get index() {
      read.add(i)
      return from + i
    },
  }))
  // Whether all of them were read since the last call.
  const readAll = () => {
    const all = read.size === length
    read.clear()
    return all
  }
  return { entries, readAll }
}

// Building a path reads every entry, so this tells when one is built again.
it('reads all of a part only when its path has to change', async () => {
  const older = countedEntries(0, 1000)
  const latest = countedEntries(1000, 1000)
  const source = (entries: readonly OwnMessageEntry[]) =>
    listSource(messages, {
      head: 1000,
      prefix: older.entries,
      latest: entries,
    })
  const readAll = () => ({ older: older.readAll(), latest: latest.readAll() })
  await render({ ownMessageSource: source(latest.entries) })
  const onDraw = readAll()
  await scrollToEdge(0)
  pointAt(500, 1042)
  const onScrollAndPoint = readAll()
  await render({ ownMessageSource: source([...latest.entries]) })
  const onUpdate = readAll()

  const actual = () => ({ onDraw, onScrollAndPoint, onUpdate })
  expect(actual()).toEqual({
    onDraw: { older: true, latest: true },
    onScrollAndPoint: { older: false, latest: false },
    onUpdate: { older: false, latest: true },
  })
})

it.each([
  { name: 'scrolls the conversation', ctrlKey: false, expected: -100 },
  { name: 'leaves a zoom alone', ctrlKey: true, expected: 0 },
])('$name with the wheel over the ticks', async ({ ctrlKey, expected }) => {
  await render()
  const scroll = find('.conversation-scroll')
  await scrollToEdge(scroll.scrollHeight)
  const before = scroll.scrollTop
  act(() => {
    find('.own-message-ticks').dispatchEvent(
      new WheelEvent('wheel', { bubbles: true, deltaY: -100, ctrlKey }),
    )
  })
  await nextFrames()

  expect(Math.round(scroll.scrollTop - before)).toBe(expected)
})

// The phone, with the clock the ticks hide by stopped.
async function renderPhone(overrides: Overrides = {}) {
  vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout', 'Date'] })
  await render({ isMobile: true, ...overrides })
}

function wait(ms: number) {
  act(() => {
    vi.advanceTimersByTime(ms)
  })
}

const ticksVisible = () =>
  window.getComputedStyle(find('.own-message-ticks')).visibility === 'visible'

async function userScroll(top: number) {
  act(() => {
    find('.conversation-scroll').dispatchEvent(
      new TouchEvent('touchmove', { bubbles: true }),
    )
  })
  await scrollToEdge(top)
}

const bottomTop = () => {
  const scroll = find('.conversation-scroll')
  return scroll.scrollHeight - scroll.clientHeight
}

// A finger on the ticks, at the height of `position` among `count`.
function finger(
  type: 'pointerdown' | 'pointermove' | 'pointerup' | 'pointercancel',
  position: number,
  { pointerId = 1, dx = 0, count = 142 } = {},
) {
  const rail = box('.own-message-ticks')
  act(() => {
    find('.own-message-ticks').dispatchEvent(
      new PointerEvent(type, {
        bubbles: true,
        pointerId,
        clientX: rail.right - 5 + dx,
        clientY: rail.top + (rail.height * position) / count,
      }),
    )
  })
}

const scrollOverflow = () =>
  window.getComputedStyle(find('.conversation-scroll')).overflowY

it('shows on the iPhone by a scroll of the user until a second after it stops', async () => {
  await renderPhone()
  const before = ticksVisible()
  await userScroll(300)
  const scrolled = ticksVisible()
  // Momentum: scrolls with no input, past a second after the last one.
  wait(900)
  await scrollToEdge(250)
  wait(900)
  await scrollToEdge(200)
  wait(999)
  const momentum = ticksVisible()
  wait(1)

  const actual = () => ({ before, scrolled, momentum, after: ticksVisible() })
  expect(actual()).toEqual({
    before: false,
    scrolled: true,
    momentum: true,
    after: false,
  })
})

it('does not show on the iPhone by scrolls that are not the user’s', async () => {
  await renderPhone()
  await scrollToEdge(300)
  const moved = ticksVisible()
  await userScroll(bottomTop() - 10)
  const atBottom = ticksVisible()
  wait(1001)
  await scrollToEdge(200)

  const actual = () => ({ moved, atBottom, late: ticksVisible() })
  expect(actual()).toEqual({ moved: false, atBottom: false, late: false })
})

it('hides on the iPhone while the latest is followed at the bottom', async () => {
  await renderPhone()
  await userScroll(300)
  wait(600)
  await scrollToEdge(bottomTop())
  wait(200)
  await scrollToEdge(bottomTop() - 10)
  wait(200)

  expect(ticksVisible()).toBe(false)
})

it('takes a touch at the right edge of the iPhone only while showing', async () => {
  await renderPhone()
  const hit = (fromRight: number) => {
    const area = box('.conversation-timeline-area')
    return Boolean(
      document
        .elementFromPoint(area.right - fromRight, area.top + area.height / 2)
        ?.closest('.own-message-ticks'),
    )
  }
  const hidden = hit(27)
  await userScroll(300)
  const mid = box('.conversation-timeline-area')
  console.log(
    JSON.stringify({
      window: [window.innerWidth, window.innerHeight],
      area: mid,
      rail: box('.own-message-ticks'),
      button: box('.conversation-back-to-latest'),
      at: document
        .elementFromPoint(mid.right - 27, mid.top + mid.height / 2)
        ?.outerHTML.slice(0, 200),
    }),
  )

  const actual = () => ({ hidden, inside: hit(27), outside: hit(29) })
  expect(actual()).toEqual({ hidden: false, inside: true, outside: false })
})

it('follows a finger on the ticks, also off to the side', async () => {
  await renderPhone()
  await userScroll(300)
  finger('pointerdown', 41)
  const down = rows()
  finger('pointermove', 0, { dx: -300 })
  const moved = rows()
  finger('pointerdown', 121, { pointerId: 2 })
  finger('pointermove', 121, { pointerId: 2 })
  finger('pointerup', 121, { pointerId: 2 })

  const actual = () => ({ down, moved, second: rows() })
  const top = [
    '* 01-02 11:30 | Request 10',
    '01-02 11:30 | Request 20',
    'Request 30',
  ]
  expect(actual()).toEqual({
    down: [
      '01-02 11:30 | Request 20',
      'Request 30',
      '* 01-02 11:30 | Request 40',
      '01-02 11:30 | Request 50',
      '01-02 11:30 | Request 60',
    ],
    moved: top,
    second: top,
  })
})

const toLoaded = { highlighted: ['Second request'], opened: [], placed: [''] }
const toUnloaded = { highlighted: [], opened: [['entry-10']], placed: [] }

it.each([
  { name: 'a loaded message', from: 10, to: 121, expected: toLoaded },
  { name: 'a message not loaded yet', from: 121, to: 10, expected: toUnloaded },
  { name: 'a loaded message tapped', from: 121, to: 121, expected: toLoaded },
  {
    name: 'an unloaded message tapped',
    from: 10,
    to: 10,
    expected: toUnloaded,
  },
])(
  'moves once to $name as the finger lifts',
  async ({ from, to, expected }) => {
    const open = vi.fn()
    await renderPhone({ ownMessageSource: listSource(messages, { open }) })
    await userScroll(300)
    // How the conversation could scroll as each move was made.
    const placed: string[] = []
    vi.spyOn(Element.prototype, 'scrollIntoView').mockImplementation(() => {
      placed.push(find('.conversation-scroll').style.overflow)
    })
    finger('pointerdown', from)
    if (from !== to) finger('pointermove', to)
    finger('pointerup', to)
    press()

    const actual = () => ({
      highlighted: highlighted(),
      opened: open.mock.calls,
      placed,
    })
    expect(actual()).toEqual(expected)
  },
)

it('gives up a finger that is cancelled', async () => {
  const open = vi.fn()
  await renderPhone({ ownMessageSource: listSource(messages, { open }) })
  await userScroll(300)
  finger('pointerdown', 10)
  const held = scrollOverflow()
  finger('pointercancel', 10)

  const actual = () => ({
    held,
    released: scrollOverflow(),
    rows: rows(),
    opened: open.mock.calls,
    highlighted: highlighted(),
  })
  expect(actual()).toEqual({
    held: 'hidden',
    released: 'auto',
    rows: [],
    opened: [],
    highlighted: [],
  })
})

it.each([{ end: 'pointerup' }, { end: 'pointercancel' }] as const)(
  'stays under a finger until a second after $end',
  async ({ end }) => {
    await renderPhone()
    await userScroll(300)
    finger('pointerdown', 121)
    // A correction of the position, which scrolls under the finger.
    await scrollToEdge(250)
    wait(5000)
    const held = ticksVisible()
    finger(end, 121)
    wait(999)
    const lifted = ticksVisible()
    wait(1)

    const actual = () => ({ held, lifted, after: ticksVisible() })
    expect(actual()).toEqual({ held: true, lifted: true, after: false })
  },
)

function touchTicks(type: 'touchstart' | 'touchmove', clientY: number) {
  const target = find('.own-message-ticks')
  const clientX = target.getBoundingClientRect().right - 5
  const touches = [new Touch({ identifier: 1, target, clientX, clientY })]
  act(() => {
    target.dispatchEvent(
      new TouchEvent(type, { bubbles: true, cancelable: true, touches }),
    )
  })
}

it('keeps the keyboard of the iPhone up under a drag and a tap on the ticks', async () => {
  await renderPhone()
  const field = () => find('textarea[aria-label="Message"]')
  act(() => {
    field().focus()
  })
  await nextFrames()
  await userScroll(100)
  const composerTop = box('.conversation-composer').top
  touchTicks('touchstart', composerTop - 100)
  touchTicks('touchmove', composerTop + 1)
  const dragged = document.activeElement === field()
  finger('pointerdown', 121)
  // A synthetic event moves no focus, so this tells whether a real one would.
  let prevented = false
  act(() => {
    prevented = !find('.own-message-ticks').dispatchEvent(
      new MouseEvent('mousedown', { bubbles: true, cancelable: true }),
    )
  })
  finger('pointerup', 121)
  press()

  const actual = () => ({
    dragged,
    prevented,
    tapped: document.activeElement === field(),
  })
  expect(actual()).toEqual({ dragged: true, prevented: true, tapped: true })
})

it('leaves the button to the latest pressable under the ticks', async () => {
  await renderPhone()
  await userScroll(300)
  const rail = box('.own-message-ticks')
  const button = box('.conversation-back-to-latest')
  const x = button.right - 4
  const y = button.top + button.height / 2
  const hit = document.elementFromPoint(x, y)

  const actual = () => ({
    overTicks: x > rail.left && y < rail.bottom,
    button: Boolean(hit?.closest('.conversation-back-to-latest')),
  })
  expect(actual()).toEqual({ overTicks: true, button: true })
})

it('does not build the paths again as the iPhone ticks come and go', async () => {
  const older = countedEntries(0, 1000)
  const latest = countedEntries(1000, 1000)
  await renderPhone({
    ownMessageSource: listSource(messages, {
      head: 1000,
      prefix: older.entries,
      latest: latest.entries,
    }),
  })
  const readAll = () => ({ older: older.readAll(), latest: latest.readAll() })
  readAll()
  await userScroll(300)
  finger('pointerdown', 500, { count: 1042 })
  finger('pointermove', 600, { count: 1042 })
  finger('pointercancel', 600, { count: 1042 })
  wait(1000)
  await userScroll(200)

  expect(readAll()).toEqual({ older: false, latest: false })
})

it('gives up a finger on ticks that go away', async () => {
  await renderPhone()
  await userScroll(300)
  finger('pointerdown', 10)
  const held = scrollOverflow()
  await render({
    isMobile: true,
    ownMessageSource: listSource(messages, { complete: false }),
  })
  const released = scrollOverflow()
  await render({ isMobile: true })

  const actual = () => ({ held, released, rows: rows() })
  expect(actual()).toEqual({ held: 'hidden', released: 'auto', rows: [] })
})

it('takes a finger again after the layout changed under one', async () => {
  await renderPhone()
  await userScroll(300)
  finger('pointerdown', 10)
  // Turned sideways and back, with the finger down all along.
  await render({ isMobile: false })
  await render({ isMobile: true })
  const back = rows()
  await userScroll(200)
  finger('pointerdown', 121, { pointerId: 2 })

  const actual = () => ({ back, again: rows(), held: scrollOverflow() })
  expect(actual()).toEqual({
    back: [],
    again: [
      '01-02 11:30 | Request 60',
      '01-02 11:30 | First request',
      '* 01-02 11:30 | Second request',
    ],
    held: 'hidden',
  })
})
