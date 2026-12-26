import '#index.css'

import { act, type ComponentProps } from 'react'
import { createRoot, type Root } from 'react-dom/client'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import { userEvent } from 'vitest/browser'

import { ConversationPane } from '#components/conversation-pane'
import { ConversationPaneView } from '#components/conversation-pane-view'
import { ownEntries, type OwnMessageEntry } from '#components/own-message-list'
import {
  sampleTodo,
  sessionWaitingForCritReview,
} from '#components/pending-cards-fixtures.test'
import type { OwnMessageSource } from '#components/use-own-message-move'
import { SessionOperationProvider } from '#session-operation-context'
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
  text:
    index === 10
      ? '[Sample link](https://example.com)'
      : `Sample reply ${String(index)}`,
}))

const messages: ChatItem[] = [
  ownMessage('first', 'First request\nwith a second line'),
  ...replies,
  ownMessage('second', 'Second request'),
  ...replies,
]

const first = '[data-message-id="first"]'
const second = '[data-message-id="second"]'
const firstBand = ['You · Jan 2, 2020 11:30', 'First request']
const secondBand = ['You · Jan 2, 2020 11:30', 'Second request']

beforeEach(() => {
  sessionCount += 1
  session = sessionWaitingForCritReview(
    `band-session-${String(sessionCount)}`,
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
  vi.unstubAllGlobals()
})

async function nextFrames() {
  await act(async () => {
    await new Promise((resolve) => {
      window.requestAnimationFrame(() => window.requestAnimationFrame(resolve))
    })
  })
}

async function render(
  overrides: Partial<ComponentProps<typeof ConversationPaneView>> = {},
) {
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

// Puts an edge of the element `below` pixels under the top of the conversation.
async function scrollTo(
  selector: string,
  edge: 'top' | 'bottom',
  below: number,
) {
  const scroll = find('.conversation-scroll')
  act(() => {
    scroll.scrollTop +=
      find(selector).getBoundingClientRect()[edge] -
      scroll.getBoundingClientRect().top -
      below
  })
  await nextFrames()
}

function band() {
  const spans = container.querySelectorAll('.own-message-band span')
  return spans.length === 0
    ? null
    : Array.from(spans, (span) => span.textContent)
}

it('shows your message only while all of it is above the conversation', async () => {
  await render()
  const atLatest = band()
  await scrollTo(second, 'bottom', 5)
  const partlyVisible = band()
  await scrollTo(second, 'bottom', -1)
  const hidden = band()
  await scrollTo(second, 'top', 40)
  const beforeSecond = band()
  await scrollTo(first, 'top', 10)
  const atTop = band()

  const actual = () => ({
    atLatest,
    partlyVisible,
    hidden,
    beforeSecond,
    atTop,
  })
  expect(actual()).toEqual({
    atLatest: secondBand,
    partlyVisible: null,
    hidden: secondBand,
    beforeSecond: firstBand,
    atTop: null,
  })
})

// The band is 36px high, and 44px on the iPhone.
it.each([
  {
    name: 'hides when your next message is under the band',
    isMobile: false,
    below: 30,
    expected: null,
  },
  {
    name: 'keeps the band while your next message is below it',
    isMobile: false,
    below: 40,
    expected: firstBand,
  },
  {
    name: 'measures the taller band of the iPhone',
    isMobile: true,
    below: 40,
    expected: null,
  },
])('$name', async ({ isMobile, below, expected }) => {
  await render({ isMobile })
  await scrollTo(second, 'top', below)

  expect(band()).toEqual(expected)
})

it('shows the time of a message shown as the record of an answer', async () => {
  await render({
    messages: [
      {
        type: 'user',
        id: 'first',
        text: 'First request',
        timestamp,
        proposalAnswer: {
          seq: 4,
          title: 'Pick a format',
          choice: 'Format A',
          comment: null,
        },
      },
      ...replies,
    ],
  })

  expect(band()).toEqual(firstBand)
})

it('follows the messages that arrive while you read', async () => {
  await render({ messages: [ownMessage('first', 'First request')] })
  const before = band()
  await render({
    messages: [ownMessage('first', 'First request'), ...replies, ...replies],
  })

  const actual = () => ({ before, after: band() })
  expect(actual()).toEqual({
    before: null,
    after: firstBand,
  })
})

it('shows nothing when messages not loaded yet come after your message', async () => {
  await render({
    messages: replies,
    latestStart: 100,
    linkedWindow: true,
    linkedWindowMessages: [ownMessage('first', 'First request'), ...replies],
    linkedWindowStart: 0,
    newerStart: 21,
  })
  await scrollTo(first, 'bottom', -1)
  const beforeGap = band()
  await scrollTo('.conversation-message-gap', 'top', 30)
  const gapUnderBand = band()
  await scrollTo('.conversation-message-gap', 'bottom', -1)

  const actual = () => ({ beforeGap, gapUnderBand, pastGap: band() })
  expect(actual()).toEqual({
    beforeGap: firstBand,
    gapUnderBand: null,
    pastGap: null,
  })
})

it('shows your message that comes after the messages not loaded yet', async () => {
  await render({
    messages: [ownMessage('second', 'Second request'), ...replies],
    latestStart: 100,
    linkedWindow: true,
    linkedWindowMessages: [ownMessage('first', 'First request'), ...replies],
    linkedWindowStart: 0,
    newerStart: 21,
  })
  await scrollTo(second, 'bottom', -1)

  expect(band()).toEqual(secondBand)
})

it.each([
  {
    name: 'treats the wheel over the band as the wheel over the conversation',
    ctrlKey: false,
    expected: { scrolled: 100, dismissed: 1 },
  },
  {
    name: 'leaves a zoom over the band to the browser',
    ctrlKey: true,
    expected: { scrolled: 0, dismissed: 0 },
  },
])('$name', async ({ ctrlKey, expected }) => {
  const onDismiss = vi.fn()
  await render({
    linkedMessageMissing: true,
    onDismissLinkedMessageMissing: onDismiss,
  })
  const scroll = find('.conversation-scroll')
  const before = scroll.scrollTop
  act(() => {
    find('.own-message-band').dispatchEvent(
      new WheelEvent('wheel', { bubbles: true, deltaY: -100, ctrlKey }),
    )
  })
  await nextFrames()

  const actual = () => ({
    scrolled: Math.round(before - scroll.scrollTop),
    dismissed: onDismiss.mock.calls.length,
  })
  expect(actual()).toEqual(expected)
})

const go = '.own-message-band-go'
const previousArrow = '[aria-label="Previous message of mine"]'
const nextArrow = '[aria-label="Next message of mine"]'

async function press(selector: string) {
  act(() => {
    find(selector).click()
  })
  await nextFrames()
}

async function touchScroll() {
  act(() => {
    find('.conversation-scroll').dispatchEvent(new Event('touchmove'))
  })
  await nextFrames()
}

function isDisabled(selector: string) {
  return find(selector).getAttribute('aria-disabled') === 'true'
}

function fromBottom() {
  const scroll = find('.conversation-scroll')
  return Math.round(
    scroll.scrollHeight - scroll.scrollTop - scroll.clientHeight,
  )
}

async function scrollUp(distance: number) {
  act(() => {
    const scroll = find('.conversation-scroll')
    scroll.scrollTop = scroll.scrollHeight - scroll.clientHeight - distance
  })
  await nextFrames()
}

function focusLook(selector: string) {
  const button = find(selector)
  const style = getComputedStyle(button)
  return {
    focused: document.activeElement === button,
    outline: style.outlineStyle,
    background: style.backgroundColor,
  }
}

function highlighted() {
  return Array.from(
    container.querySelectorAll<HTMLElement>('[data-own-message-highlighted]'),
    (element) => element.dataset['messageId'],
  )
}

const earlier = {
  id: 'earlier',
  index: 10,
  timestamp,
  text: 'Earlier request',
}
const earlierBand = ['You · Jan 2, 2020 11:30', 'Earlier request']

// The list of a conversation whose latest side starts at position 100.
function listSource(
  shown: readonly ChatItem[],
  prefix: readonly OwnMessageEntry[],
  overrides: Partial<OwnMessageSource> = {},
): OwnMessageSource {
  const latest = ownEntries([...shown], 100, 0)
  return {
    sessionId: session.id,
    head: 100,
    prefix,
    latest,
    complete: true,
    gap: null,
    read: () => ({
      entries: [...prefix, ...latest],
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

// How far under the top of the conversation the message starts.
function topOf(selector: string) {
  return Math.round(
    find(selector).getBoundingClientRect().top -
      find('.conversation-scroll').getBoundingClientRect().top,
  )
}

// Which of your two messages ↑ and ↓ count from: ↓ leads to the second from the
// first, and to the latest from the second. It moves, so it comes last.
async function countedFrom() {
  const previousDisabled = isDisabled(previousArrow)
  // The frame of an earlier move would pass for one of this move.
  container
    .querySelectorAll('[data-own-message-highlighted]')
    .forEach((element) => {
      element.removeAttribute('data-own-message-highlighted')
    })
  await press(nextArrow)
  return {
    previousDisabled,
    nextLedTo: fromBottom() === 0 ? 'the latest' : highlighted().join(),
  }
}

const fromSecond = { previousDisabled: false, nextLedTo: 'the latest' }
const fromFirst = { previousDisabled: true, nextLedTo: 'second' }

it('puts the message moved to under the band and counts from it until you scroll', async () => {
  const ownMessageSource = listSource(messages, [])
  await render({ ownMessageSource })
  await scrollTo(second, 'bottom', -1)
  find(go).focus()
  await press(go)
  const state = () => ({
    band: band(),
    previousDisabled: isDisabled(previousArrow),
  })
  const moved = { top: topOf(second), ...state() }
  await render({ messages: [...messages, ...replies], ownMessageSource })
  const afterArrivals = state()
  const focused = document.activeElement === find(go)
  await touchScroll()
  const scrolled = { band: band(), ...(await countedFrom()) }

  const actual = () => ({ moved, afterArrivals, focused, scrolled })
  expect(actual()).toEqual({
    moved: { top: 50, band: firstBand, previousDisabled: false },
    afterArrivals: { band: firstBand, previousDisabled: false },
    focused: true,
    scrolled: { band: firstBand, ...fromFirst },
  })
})

function dispatchOnScroll(event: Event, target?: string) {
  const scroll = find('.conversation-scroll')
  if (target === undefined) {
    scroll.dispatchEvent(event)
    return
  }
  const element = document.createElement(target)
  scroll.append(element)
  element.dispatchEvent(event)
  element.remove()
}

function keyDown(key: string, modifiers: KeyboardEventInit = {}) {
  return new KeyboardEvent('keydown', { bubbles: true, key, ...modifiers })
}

function pointerDown(x: number) {
  const scroll = find('.conversation-scroll')
  return new PointerEvent('pointerdown', {
    bubbles: true,
    clientX: scroll.getBoundingClientRect().left + x,
  })
}

it.each([
  {
    name: 'a page key',
    input: () => {
      dispatchOnScroll(keyDown('PageUp'))
    },
    expected: fromFirst,
  },
  {
    name: 'the wheel',
    input: () => {
      dispatchOnScroll(new WheelEvent('wheel', { deltaY: -1 }))
    },
    expected: fromFirst,
  },
  {
    name: 'a press on the scrollbar',
    input: () => {
      dispatchOnScroll(
        pointerDown(find('.conversation-scroll').clientWidth + 1),
      )
    },
    expected: fromFirst,
  },
  {
    name: 'a zoom with the wheel',
    input: () => {
      dispatchOnScroll(new WheelEvent('wheel', { deltaY: -1, ctrlKey: true }))
    },
    expected: fromSecond,
  },
  {
    name: 'a press on the conversation',
    input: () => {
      dispatchOnScroll(pointerDown(10))
    },
    expected: fromSecond,
  },
  {
    name: 'an arrow key with ⌘',
    input: () => {
      dispatchOnScroll(keyDown('ArrowUp', { metaKey: true }))
    },
    expected: fromFirst,
  },
  {
    name: 'Home with Ctrl',
    input: () => {
      dispatchOnScroll(keyDown('Home', { ctrlKey: true }))
    },
    expected: fromFirst,
  },
  {
    name: 'a page key with Ctrl',
    input: () => {
      dispatchOnScroll(keyDown('PageUp', { ctrlKey: true }))
    },
    expected: fromSecond,
  },
  {
    name: 'a page key with ⌥',
    input: () => {
      dispatchOnScroll(keyDown('PageUp', { altKey: true }))
    },
    expected: fromSecond,
  },
  {
    name: 'an arrow key in a text field',
    input: () => {
      dispatchOnScroll(keyDown('ArrowUp'), 'textarea')
    },
    expected: fromSecond,
  },
  {
    name: 'Space on a button',
    input: () => {
      dispatchOnScroll(keyDown(' '), 'button')
    },
    expected: fromSecond,
  },
])(
  'keeps the message moved to until a scroll of yours: $name',
  async ({ input, expected }) => {
    await render({ ownMessageSource: listSource(messages, []) })
    await scrollTo(second, 'bottom', -1)
    await press(go)
    act(input)
    await nextFrames()

    expect(await countedFrom()).toEqual(expected)
  },
)

it.each([
  { name: 'a link from outside', requestId: 1, expected: fromFirst },
  { name: 'a jump of its own', requestId: -1, expected: fromSecond },
])(
  'stops or keeps showing the message moved to on $name',
  async ({ requestId, expected }) => {
    const ownMessageSource = listSource(messages, [])
    await render({ ownMessageSource })
    await scrollTo(second, 'bottom', -1)
    await press(go)
    await render({
      ownMessageSource,
      linkedMessage: {
        id: 'absent',
        requestId,
        onConsumed: () => undefined,
      },
    })

    expect(await countedFrom()).toEqual(expected)
  },
)

it('keeps the message moved to when an older page is loaded', async () => {
  const ownMessageSource = listSource(messages, [])
  await render({ start: 20, ownMessageSource })
  await scrollTo(second, 'bottom', -1)
  await press(go)
  const movedTo = topOf(second)
  await render({
    messages: [...replies, ...messages],
    start: 0,
    ownMessageSource,
  })
  // Stands for keeping the position, which is no scroll of yours.
  await scrollTo(second, 'top', movedTo)

  expect(await countedFrom()).toEqual(fromSecond)
})

it('forgets the message moved to on another session', async () => {
  await render({ ownMessageSource: listSource(messages, []) })
  await scrollTo(second, 'bottom', -1)
  await press(go)
  const other = sessionWaitingForCritReview(`${session.id}-other`, {
    isWaitingForCritReview: false,
  })
  const shown = [
    ownMessage('third', 'Third request'),
    ...replies,
    ownMessage('fourth', 'Fourth request'),
    ...replies,
  ]
  await render({
    session: other,
    sessions: [other],
    messages: shown,
    ownMessageSource: listSource(shown, [], { sessionId: other.id }),
  })
  await scrollTo('[data-message-id="fourth"]', 'bottom', -1)

  const shownBand = band()

  const actual = async () => ({ band: shownBand, ...(await countedFrom()) })
  expect(await actual()).toEqual({
    band: ['You · Jan 2, 2020 11:30', 'Fourth request'],
    ...fromSecond,
  })
})

it.each([
  {
    name: 'output arrives before a queued message',
    queuedPromptId: 'sample-prompt',
    read: false,
  },
  {
    name: 'a queued message is read',
    queuedPromptId: 'sample-prompt',
    read: true,
  },
  {
    name: 'output arrives before a message queued in the terminal',
    queuedPromptId: undefined,
    read: false,
  },
  {
    name: 'a message queued in the terminal is read',
    queuedPromptId: undefined,
    read: true,
  },
])(
  'keeps the message moved to and steps from it when $name',
  async ({ queuedPromptId, read }) => {
    const key = queuedPromptId === undefined ? {} : { queuedPromptId }
    const earlierMessages = [
      ownMessage('first', 'First request'),
      ...replies,
    ] satisfies ChatItem[]
    const queued: ChatItem = {
      type: 'queued_user',
      content: [{ type: 'text', text: 'Queued request' }],
      timestamp,
      ...key,
    }
    const delivered: ChatItem = {
      type: 'user',
      id: 'read',
      text: 'Queued request',
      timestamp,
      ...key,
    }
    const before = [...earlierMessages, queued]
    const after: ChatItem[] = read
      ? [...earlierMessages, delivered, ...replies]
      : [...earlierMessages, { type: 'assistant', text: 'Late' }, queued]
    await render({
      messages: before,
      ownMessageSource: listSource(before, []),
    })
    // ↓ is disabled at the bottom.
    await scrollTo(first, 'bottom', -1)
    await press(nextArrow)
    const state = () => ({
      band: band(),
      previousDisabled: isDisabled(previousArrow),
    })
    const moved = state()
    await render({ messages: after, ownMessageSource: listSource(after, []) })
    const grown = state()
    await press(previousArrow)

    const actual = () => ({ moved, grown, back: highlighted() })
    expect(actual()).toEqual({
      moved: { band: firstBand, previousDisabled: false },
      grown: {
        // Once read, the replies after it push it above the screen.
        band: read ? ['You · Jan 2, 2020 11:30', 'Queued request'] : firstBand,
        previousDisabled: false,
      },
      back: ['first'],
    })
  },
)

it('forgets a queued message moved to that is taken back', async () => {
  const before: ChatItem[] = [
    ...messages,
    {
      type: 'queued_user',
      content: [{ type: 'text', text: 'Queued request' }],
      queuedPromptId: 'sample-prompt',
    },
  ]
  await render({
    messages: before,
    ownMessageSource: listSource(before, []),
  })
  await scrollTo(second, 'bottom', -1)
  await press(nextArrow)
  const state = () => ({
    band: band(),
    previousDisabled: isDisabled(previousArrow),
  })
  const moved = {
    ...state(),
    framed: container.querySelector<HTMLElement>(
      '[data-own-message-highlighted]',
    )?.dataset['queuedPromptId'],
  }
  await render({ messages, ownMessageSource: listSource(messages, []) })

  const actual = () => ({ moved, after: state() })
  expect(actual()).toEqual({
    moved: {
      band: secondBand,
      previousDisabled: false,
      framed: 'sample-prompt',
    },
    // Counts from the message in the band again.
    after: { band: secondBand, previousDisabled: false },
  })
})

it('keeps the band as it was when a message fails to open', async () => {
  const shown = [ownMessage('second', 'Second request'), ...replies]
  const source = (opening: boolean) => listSource(shown, [earlier], { opening })
  await render({ messages: shown, ownMessageSource: source(false) })
  await press(previousArrow)
  await render({ messages: shown, ownMessageSource: source(true) })
  await render({ messages: shown, ownMessageSource: source(false) })

  expect(band()).toEqual(secondBand)
})

it('drops a move waiting for the list for the one pressed after it', async () => {
  const shown = [ownMessage('second', 'Second request'), ...replies]
  const open = vi.fn()
  const complete = listSource(shown, [earlier])
  let loaded = false
  let finishLoading: () => void = () => undefined
  const load = vi.fn(
    () =>
      new Promise<null>((resolve) => {
        finishLoading = () => {
          loaded = true
          resolve(null)
        }
      }),
  )
  await render({
    messages: shown,
    ownMessageSource: listSource(shown, [], {
      complete: false,
      read: () =>
        loaded
          ? complete.read()
          : { entries: complete.latest, complete: false, gap: null },
      load,
      open,
    }),
  })
  await press(previousArrow)
  await press(go)
  await act(async () => {
    finishLoading()
    await Promise.resolve()
  })
  await nextFrames()

  const actual = () => ({
    loads: load.mock.calls.length,
    opened: open.mock.calls,
    highlighted: highlighted(),
  })
  expect(actual()).toEqual({
    loads: 1,
    opened: [],
    highlighted: ['second'],
  })
})

it('stops showing the message moved to on Back to latest', async () => {
  await render({
    messages: [],
    latestStart: 42,
    linkedWindow: true,
    linkedWindowMessages: messages,
    linkedWindowStart: 0,
    newerStart: 42,
    ownMessageSource: listSource(messages, []),
  })
  await scrollTo(second, 'top', 40)
  await press(go)
  const moved = band()
  await press('.conversation-back-to-latest')

  const actual = () => ({
    moved,
    after: { band: band(), previousDisabled: isDisabled(previousArrow) },
  })
  expect(actual()).toEqual({
    moved: null,
    after: { band: secondBand, previousDisabled: false },
  })
})

it('shows the message before the linked window, not one after it', async () => {
  const latest = [ownMessage('second', 'Second request'), ...replies]
  await render({
    messages: latest,
    latestStart: 100,
    linkedWindow: true,
    linkedWindowMessages: replies,
    linkedWindowStart: 30,
    newerStart: 50,
    ownMessageSource: listSource(
      latest,
      [
        { ...earlier, index: 10 },
        { id: 'later', index: 60, timestamp, text: 'Later request' },
      ],
      { gap: { first: 50, end: 100, start: 30 } },
    ),
  })
  act(() => {
    find('.conversation-scroll').scrollTop = 0
  })
  await nextFrames()

  expect(band()).toEqual(earlierBand)
})

it('lights up a button of the band reached by Tab instead of ringing it', async () => {
  await render({ ownMessageSource: listSource(messages, []) })
  find(go).focus()
  await act(() => userEvent.tab())

  expect(focusLook(previousArrow)).toEqual({
    focused: true,
    outline: 'none',
    background: 'rgb(63, 63, 70)',
  })
})

const consecutive: ChatItem[] = [
  ownMessage('first', 'First request'),
  ...replies,
  ownMessage('second', 'Second request'),
  ownMessage('third', 'Third request'),
  ...replies,
]
const third = '[data-message-id="third"]'
const thirdBand = ['You · Jan 2, 2020 11:30', 'Third request']

it.each([
  { name: 'on the desktop', isMobile: false, underBand: 50, atStart: 57 },
  { name: 'on the iPhone', isMobile: true, underBand: 58, atStart: 47 },
])(
  'steps back one by one through consecutive messages $name',
  async ({ isMobile, underBand, atStart }) => {
    await render({
      isMobile,
      messages: consecutive,
      ownMessageSource: listSource(consecutive, []),
    })
    const state = (selector: string) => ({
      top: topOf(selector),
      band: band(),
      highlighted: highlighted(),
    })
    const atLatest = band()
    await press(go)
    const atThird = state(third)
    find(previousArrow).focus()
    await press(previousArrow)
    const atSecond = state(second)
    const focused = document.activeElement === find(previousArrow)
    await press(previousArrow)

    const actual = () => ({
      atLatest,
      atThird,
      atSecond,
      focused,
      atFirst: state(first),
      handedOver: document.activeElement === find('.conversation-scroll'),
    })
    expect(actual()).toEqual({
      atLatest: thirdBand,
      atThird: { top: underBand, band: secondBand, highlighted: ['third'] },
      atSecond: { top: underBand, band: firstBand, highlighted: ['second'] },
      focused: true,
      atFirst: { top: atStart, band: null, highlighted: ['first'] },
      handedOver: true,
    })
  },
)

it.each([
  {
    name: 'a reply comes before it',
    shown: [
      { type: 'assistant' as const, text: 'Earlier reply' },
      ...consecutive,
    ],
    start: 0,
  },
  {
    name: 'the start of the session is not loaded',
    shown: consecutive,
    start: 100,
  },
])(
  'keeps your first message at the top edge when $name',
  async ({ shown, start }) => {
    await render({
      messages: shown,
      start,
      ownMessageSource: listSource(shown, []),
    })
    await press(go)
    await press(previousArrow)
    await press(previousArrow)

    const actual = () => ({ top: topOf(first), highlighted: highlighted() })
    expect(actual()).toEqual({ top: 14, highlighted: ['first'] })
  },
)

it('steps back with the band from the message Alt-ArrowUp moved to', async () => {
  await render({
    messages: consecutive,
    ownMessageSource: listSource(consecutive, []),
  })
  act(() => {
    window.dispatchEvent(
      new KeyboardEvent('keydown', { key: 'ArrowUp', altKey: true }),
    )
  })
  await nextFrames()
  const moved = { band: band(), highlighted: highlighted() }
  await press(previousArrow)

  const actual = () => ({
    moved,
    back: { band: band(), highlighted: highlighted() },
  })
  expect(actual()).toEqual({
    moved: { band: secondBand, highlighted: ['third'] },
    back: { band: firstBand, highlighted: ['second'] },
  })
})

it('moves with Alt-ArrowUp from the message the band moved to', async () => {
  await render({ ownMessageSource: listSource(messages, []) })
  await press(go)
  act(() => {
    window.dispatchEvent(
      new KeyboardEvent('keydown', { key: 'ArrowUp', altKey: true }),
    )
  })
  await nextFrames()

  const actual = () => ({ band: band(), highlighted: highlighted() })
  expect(actual()).toEqual({ band: null, highlighted: ['first'] })
})

it('shows your message from before the loaded ones once the list arrives', async () => {
  const shown = [...replies, ownMessage('second', 'Second request'), ...replies]
  const incomplete = listSource(shown, [], {
    latest: [],
    complete: false,
  })
  await render({ messages: shown, ownMessageSource: incomplete })
  await scrollTo(second, 'top', 200)
  const before = band()
  await render({
    messages: shown,
    ownMessageSource: listSource(shown, [earlier]),
  })

  const actual = () => ({ before, after: band() })
  expect(actual()).toEqual({ before: null, after: earlierBand })
})

it('shows your message among the messages not loaded yet', async () => {
  const latest = [ownMessage('second', 'Second request'), ...replies]
  const window = [ownMessage('first', 'First request'), ...replies]
  await render({
    messages: latest,
    latestStart: 100,
    linkedWindow: true,
    linkedWindowMessages: window,
    linkedWindowStart: 0,
    newerStart: 21,
    ownMessageSource: listSource(
      latest,
      [
        { id: 'first', index: 0, timestamp, text: 'First request' },
        { ...earlier, index: 50 },
      ],
      { gap: { first: 21, end: 100, start: 0 } },
    ),
  })
  await scrollTo(first, 'bottom', -1)
  const beforeGap = band()
  await scrollTo('.conversation-message-gap', 'top', 30)

  const actual = () => ({ beforeGap, gapUnderBand: band() })
  expect(actual()).toEqual({
    beforeGap: firstBand,
    gapUnderBand: earlierBand,
  })
})

it('gives up an opening message for the one pressed after it', async () => {
  const shown = [ownMessage('second', 'Second request'), ...replies]
  const open = vi.fn()
  const cancel = vi.fn()
  const source = (opening: boolean) =>
    listSource(shown, [earlier], { open, cancel, opening })
  await render({ messages: shown, ownMessageSource: source(false) })
  await press(previousArrow)
  await render({ messages: shown, ownMessageSource: source(true) })
  await touchScroll()
  await press(previousArrow)
  const whileOpening = { band: band(), cancelled: cancel.mock.calls.length }
  await press(go)

  const actual = () => ({
    whileOpening,
    opened: open.mock.calls,
    cancelled: cancel.mock.calls.length,
    highlighted: highlighted(),
  })
  expect(actual()).toEqual({
    whileOpening: { band: secondBand, cancelled: 0 },
    opened: [['earlier']],
    cancelled: 1,
    highlighted: ['second'],
  })
})

const older = { id: 'older', index: 5, timestamp, text: 'Older request' }

// Returns whether the browser is kept from scrolling.
async function altArrow(key: 'ArrowUp' | 'ArrowDown', repeat = false) {
  const event = new KeyboardEvent('keydown', {
    key,
    repeat,
    altKey: true,
    cancelable: true,
  })
  act(() => {
    window.dispatchEvent(event)
  })
  await nextFrames()
  return event.defaultPrevented
}

it('counts the presses made while a message is opening from that message', async () => {
  const shown = [ownMessage('second', 'Second request'), ...replies]
  const open = vi.fn()
  const cancel = vi.fn()
  const source = (opening: boolean) =>
    listSource(shown, [older, earlier], { open, cancel, opening })
  await render({ messages: shown, ownMessageSource: source(false) })
  await press(previousArrow)
  await render({ messages: shown, ownMessageSource: source(true) })
  const openingEarlier = [previousArrow, nextArrow].map(isDisabled)
  await altArrow('ArrowUp')
  await render({ messages: shown, ownMessageSource: source(true) })
  const openingOlder = [previousArrow, nextArrow].map(isDisabled)
  const prevented = [
    await altArrow('ArrowUp'),
    await altArrow('ArrowDown', true),
  ]
  await press(nextArrow)
  await altArrow('ArrowDown')

  const actual = () => ({
    openingEarlier,
    openingOlder,
    prevented,
    opened: open.mock.calls,
    cancelled: cancel.mock.calls.length,
    highlighted: highlighted(),
  })
  expect(actual()).toEqual({
    openingEarlier: [false, false],
    openingOlder: [true, false],
    prevented: [true, true],
    opened: [['earlier'], ['older'], ['earlier']],
    cancelled: 3,
    highlighted: ['second'],
  })
})

it.each([
  { name: 'the band', how: 'band' as const, scrolled: 300, taken: false },
  { name: 'the band', how: 'band' as const, scrolled: 0, taken: false },
  { name: 'Alt-ArrowDown', how: 'key' as const, scrolled: 300, taken: true },
  { name: 'Alt-ArrowDown', how: 'key' as const, scrolled: 0, taken: true },
])(
  'gives up opening your last message for the latest with $name, $scrolled px up',
  async ({ how, scrolled, taken }) => {
    const onBackToLatest = vi.fn()
    const show = (opening: boolean) =>
      render({
        messages: replies,
        ownMessageSource: listSource(replies, [earlier], { opening }),
        onBackToLatest,
      })
    await show(false)
    await altArrow('ArrowUp')
    await show(true)
    await scrollUp(scrolled)
    const nextDisabled = isDisabled(nextArrow)
    const prevented = await askForNext(how)

    const actual = () => ({
      nextDisabled,
      prevented,
      fromBottom: fromBottom(),
      latest: onBackToLatest.mock.calls.length,
    })
    expect(actual()).toEqual({
      nextDisabled: false,
      prevented: taken,
      fromBottom: 0,
      latest: 1,
    })
  },
)

async function cmdDown() {
  const event = new KeyboardEvent('keydown', {
    key: 'ArrowDown',
    metaKey: true,
    cancelable: true,
  })
  act(() => {
    window.dispatchEvent(event)
  })
  await nextFrames()
  return event.defaultPrevented
}

it.each([
  { name: 'Alt-ArrowUp', start: () => altArrow('ArrowUp') },
  { name: '↑ of the band', start: () => press(previousArrow) },
  { name: 'a tick', start: () => press('.own-message-ticks') },
])(
  'gives up opening a message asked for with $name on Cmd+Down at the bottom',
  async ({ start }) => {
    const open = vi.fn()
    const onBackToLatest = vi.fn()
    const show = (opening: boolean) =>
      render({
        messages: replies,
        ownMessageSource: listSource(replies, [older, earlier], {
          open,
          opening,
        }),
        onBackToLatest,
      })
    await show(false)
    await start()
    await show(true)
    const prevented = await cmdDown()

    const actual = () => ({
      opens: open.mock.calls.length,
      prevented,
      fromBottom: fromBottom(),
      latest: onBackToLatest.mock.calls.length,
    })
    expect(actual()).toEqual({
      opens: 1,
      prevented: true,
      fromBottom: 0,
      latest: 1,
    })
  },
)

it.each([
  {
    name: 'gives up a move with Alt-ArrowUp waiting for the list on Cmd+Down',
    start: () => altArrow('ArrowUp'),
    linkOpening: false,
    expected: { prevented: true, latest: 1 },
  },
  {
    name: 'gives up a move with ↑ of the band waiting for the list on Cmd+Down',
    start: () => press(previousArrow),
    linkOpening: false,
    expected: { prevented: true, latest: 1 },
  },
  {
    name: 'leaves Cmd+Down to the browser while a link from outside is opening',
    start: () => altArrow('ArrowUp'),
    linkOpening: true,
    expected: { prevented: false, latest: 0 },
  },
])('$name', async ({ start, linkOpening, expected }) => {
  const shown = [ownMessage('second', 'Second request'), ...replies]
  const complete = listSource(shown, [earlier])
  const open = vi.fn()
  const onBackToLatest = vi.fn()
  let loaded = false
  let finishLoad: (error: null) => void = () => undefined
  const list = new Promise<null>((resolve) => {
    finishLoad = resolve
  })
  const load = vi.fn(() => list)
  await render({
    messages: shown,
    ownMessageSource: listSource(shown, [], {
      complete: false,
      read: () =>
        loaded ? complete.read() : { entries: [], complete: false, gap: null },
      load,
      open,
      linkOpening,
    }),
    onBackToLatest,
  })
  await start()
  const prevented = await cmdDown()
  await act(async () => {
    loaded = true
    finishLoad(null)
    await list
  })
  await nextFrames()

  const actual = () => ({
    loads: load.mock.calls.length,
    prevented,
    opened: open.mock.calls,
    fromBottom: fromBottom(),
    latest: onBackToLatest.mock.calls.length,
  })
  expect(actual()).toEqual({
    loads: 1,
    opened: [],
    fromBottom: 0,
    ...expected,
  })
})

it.each([
  {
    name: 'counts a press of the key after one of the band',
    keys: ['ArrowUp'] as const,
    expected: { opened: [['older']], highlighted: [], latest: 0 },
  },
  {
    name: 'ignores a press with no message to lead to',
    keys: ['ArrowUp', 'ArrowUp', 'ArrowDown', 'ArrowDown'] as const,
    expected: { opened: [], highlighted: ['second'], latest: 0 },
  },
  {
    name: 'comes back down to a loaded message',
    keys: ['ArrowUp', 'ArrowDown', 'ArrowDown'] as const,
    expected: { opened: [], highlighted: ['second'], latest: 0 },
  },
  {
    name: 'moves to the latest past your last message',
    keys: ['ArrowDown', 'ArrowDown'] as const,
    expected: { opened: [], highlighted: [], latest: 1 },
  },
  {
    name: 'stays at the latest on a further press down',
    keys: ['ArrowDown', 'ArrowDown', 'ArrowDown'] as const,
    expected: { opened: [], highlighted: [], latest: 1 },
  },
  {
    name: 'comes back up from the latest to your last message',
    keys: ['ArrowDown', 'ArrowDown', 'ArrowUp'] as const,
    expected: { opened: [], highlighted: ['second'], latest: 0 },
  },
  {
    name: 'counts ↓ of the band at the bottom',
    keys: ['band ↓'] as const,
    expected: { opened: [], highlighted: ['second'], latest: 0 },
  },
])('$name while the list loads', async ({ keys, expected }) => {
  const shown = [ownMessage('second', 'Second request'), ...replies]
  const complete = listSource(shown, [older, earlier])
  const open = vi.fn()
  const onBackToLatest = vi.fn()
  let loaded = false
  let finishLoad: (error: null) => void = () => undefined
  const list = new Promise<null>((resolve) => {
    finishLoad = resolve
  })
  await render({
    messages: shown,
    ownMessageSource: listSource(shown, [], {
      complete: false,
      read: () =>
        loaded
          ? complete.read()
          : { entries: complete.latest, complete: false, gap: null },
      load: () => list,
      open,
    }),
    onBackToLatest,
  })
  await press(previousArrow)
  // The conversation is still at the bottom.
  const nextDisabled = isDisabled(nextArrow)
  for (const key of keys) {
    if (key === 'band ↓') await press(nextArrow)
    else await altArrow(key)
  }
  await act(async () => {
    loaded = true
    finishLoad(null)
    await list
  })
  await nextFrames()

  const actual = () => ({
    nextDisabled,
    opened: open.mock.calls,
    highlighted: highlighted(),
    latest: onBackToLatest.mock.calls.length,
  })
  expect(actual()).toEqual({ nextDisabled: false, ...expected })
})

it.each([
  {
    name: 'moves on from the opening message',
    prefix: [older, earlier],
    expected: [['earlier'], ['older']],
  },
  {
    name: 'opens the opening message again when nothing comes before it',
    prefix: [earlier],
    expected: [['earlier'], ['earlier']],
  },
])(
  '$name once a list asked for while opening arrives',
  async ({ prefix, expected }) => {
    const shown = [ownMessage('second', 'Second request'), ...replies]
    const complete = listSource(shown, prefix)
    const open = vi.fn()
    let lost = false
    let finishLoad: (error: null) => void = () => undefined
    const list = new Promise<null>((resolve) => {
      finishLoad = resolve
    })
    const source = (opening: boolean) =>
      listSource(shown, prefix, {
        read: () =>
          lost
            ? { entries: complete.latest, complete: false, gap: null }
            : complete.read(),
        load: () => list,
        open,
        opening,
      })
    await render({ messages: shown, ownMessageSource: source(false) })
    await press(previousArrow)
    await render({ messages: shown, ownMessageSource: source(true) })
    lost = true
    await altArrow('ArrowUp')
    await render({ messages: shown, ownMessageSource: source(false) })
    await act(async () => {
      lost = false
      finishLoad(null)
      await list
    })

    expect(open.mock.calls).toEqual(expected)
  },
)

it.each([
  {
    name: 'loads the list before moving back past the latest side',
    error: null,
    expected: { opened: [['earlier']], errors: [] },
  },
  {
    name: 'reports a list that fails to load',
    error: 'Sample error',
    expected: { opened: [], errors: [['Sample error']] },
  },
])('$name', async ({ error, expected }) => {
  const shown = [ownMessage('second', 'Second request'), ...replies]
  const open = vi.fn()
  const setError = vi.fn()
  const complete = listSource(shown, [earlier])
  let loaded = false
  await render({
    messages: shown,
    ownMessageSource: listSource(shown, [], {
      complete: false,
      read: () =>
        loaded
          ? complete.read()
          : { entries: complete.latest, complete: false, gap: null },
      load: () => {
        loaded = error === null
        return Promise.resolve(error)
      },
      open,
      setError,
    }),
  })
  await press(previousArrow)

  const actual = () => ({
    opened: open.mock.calls,
    errors: setError.mock.calls,
  })
  expect(actual()).toEqual(expected)
})

it('does not move while a link from outside is opening', async () => {
  const shown = [ownMessage('second', 'Second request'), ...replies]
  const open = vi.fn()
  await render({
    messages: shown,
    ownMessageSource: listSource(shown, [earlier], {
      open,
      linkOpening: true,
    }),
  })
  await press(previousArrow)
  await press(go)

  const actual = () => ({ opened: open.mock.calls, moved: highlighted() })
  expect(actual()).toEqual({ opened: [], moved: [] })
})

it('keeps one placeholder with the band while its up arrow loads and opens', async () => {
  const shown = [ownMessage('second', 'Second request'), ...replies]
  const complete = listSource(shown, [earlier])
  const open = vi.fn()
  let loaded = false
  let finishLoad: (error: null) => void = () => undefined
  const list = new Promise<null>((resolve) => {
    finishLoad = resolve
  })
  const source = (opening: boolean) =>
    listSource(shown, [], {
      complete: false,
      read: () =>
        loaded
          ? complete.read()
          : { entries: complete.latest, complete: false, gap: null },
      load: () => list,
      open,
      opening,
    })
  const onPage = () => ({
    bands: container.querySelectorAll('.own-message-band').length,
    placeholders: container.querySelectorAll(
      '[role="status"][aria-label="Loading your message"]',
    ).length,
  })
  await render({ messages: shown, ownMessageSource: source(false) })
  const before = onPage()
  await press(previousArrow)
  const waitingForList = onPage()
  await act(async () => {
    loaded = true
    finishLoad(null)
    await list
  })
  await render({ messages: shown, ownMessageSource: source(true) })

  const actual = () => ({
    before,
    waitingForList,
    opening: onPage(),
    opened: open.mock.calls,
  })
  expect(actual()).toEqual({
    before: { bands: 1, placeholders: 0 },
    waitingForList: { bands: 1, placeholders: 1 },
    opening: { bands: 1, placeholders: 1 },
    opened: [['earlier']],
  })
})

// Returns whether a key press was taken from the browser.
async function askForNext(how: 'band' | 'key') {
  if (how === 'band') {
    await press(nextArrow)
    return false
  }
  const event = new KeyboardEvent('keydown', {
    key: 'ArrowDown',
    altKey: true,
    cancelable: true,
  })
  act(() => {
    window.dispatchEvent(event)
  })
  await nextFrames()
  return event.defaultPrevented
}

it.each([
  { name: 'the band', how: 'band' as const, taken: false },
  { name: 'Alt-ArrowDown', how: 'key' as const, taken: true },
])(
  'moves to the latest past your last message with $name',
  async ({ how, taken }) => {
    const onBackToLatest = vi.fn()
    await render({
      ownMessageSource: listSource(messages, []),
      onBackToLatest,
    })
    await scrollTo(second, 'bottom', -1)
    const prevented = await askForNext(how)

    const actual = () => ({
      prevented,
      fromBottom: fromBottom(),
      calls: onBackToLatest.mock.calls.length,
    })
    expect(actual()).toEqual({ prevented: taken, fromBottom: 0, calls: 1 })
  },
)

it.each([
  { name: 'the band', how: 'band' as const, taken: false },
  { name: 'Alt-ArrowDown', how: 'key' as const, taken: true },
])(
  'moves to your last message, then to the latest, with $name',
  async ({ how, taken }) => {
    const onBackToLatest = vi.fn()
    await render({
      ownMessageSource: listSource(messages, []),
      onBackToLatest,
    })
    await scrollTo(first, 'bottom', -1)
    const state = async () => ({
      taken: await askForNext(how),
      atLatest: fromBottom() === 0,
      calls: onBackToLatest.mock.calls.length,
    })
    const once = { ...(await state()), framed: highlighted() }
    const twice = await state()

    const actual = () => ({ once, twice })
    expect(actual()).toEqual({
      once: { taken, atLatest: false, calls: 0, framed: ['second'] },
      twice: { taken, atLatest: true, calls: 1 },
    })
  },
)

it.each([
  { name: 'the band', how: 'band' as const },
  { name: 'Alt-ArrowDown', how: 'key' as const },
])(
  'does not move to the latest with $name while a link from outside is opening',
  async ({ how }) => {
    const onBackToLatest = vi.fn()
    await render({
      ownMessageSource: listSource(messages, [], { linkOpening: true }),
      onBackToLatest,
    })
    await scrollTo(second, 'bottom', -1)
    const before = fromBottom()
    const taken = await askForNext(how)

    const actual = () => ({
      taken,
      moved: before - fromBottom(),
      calls: onBackToLatest.mock.calls.length,
    })
    expect(actual()).toEqual({ taken: false, moved: 0, calls: 0 })
  },
)

it('disables ↓ at the bottom with a later message of yours', async () => {
  const shown = [
    ownMessage('first', 'First request'),
    ...replies,
    ownMessage('second', 'Second request'),
  ]
  await render({
    messages: shown,
    ownMessageSource: listSource(shown, []),
  })

  const actual = () => ({ band: band(), disabled: isDisabled(nextArrow) })
  expect(actual()).toEqual({ band: firstBand, disabled: true })
})

it('moves to the latest with Alt-ArrowDown with no message of yours', async () => {
  await render({
    messages: replies,
    ownMessageSource: listSource(replies, []),
  })
  await scrollUp(300)
  const taken = await askForNext('key')

  const actual = () => ({ taken, fromBottom: fromBottom() })
  expect(actual()).toEqual({ taken: true, fromBottom: 0 })
})

it('leaves Alt-ArrowDown to the browser at the bottom past your last message', async () => {
  const onBackToLatest = vi.fn()
  await render({ ownMessageSource: listSource(messages, []), onBackToLatest })
  const taken = await askForNext('key')

  const actual = () => ({ taken, calls: onBackToLatest.mock.calls.length })
  expect(actual()).toEqual({ taken: false, calls: 0 })
})

it('stays put on a lone Alt-ArrowDown at the bottom once the list arrives', async () => {
  const shown = [ownMessage('second', 'Second request'), ...replies]
  let loaded = false
  const load = vi.fn(() => {
    loaded = true
    return Promise.resolve(null)
  })
  const onBackToLatest = vi.fn()
  await render({
    messages: shown,
    ownMessageSource: listSource(shown, [], {
      latest: [],
      complete: false,
      read: () => ({
        entries: loaded ? ownEntries(shown, 100, 0) : [],
        complete: loaded,
        gap: null,
      }),
      load,
    }),
    onBackToLatest,
  })
  await altArrow('ArrowDown')

  const actual = () => ({
    loads: load.mock.calls.length,
    latest: onBackToLatest.mock.calls.length,
  })
  expect(actual()).toEqual({ loads: 1, latest: 0 })
})

it.each([
  { name: 'the band', how: 'band' as const },
  { name: 'Alt-ArrowDown', how: 'key' as const },
])('loads the list before moving to the latest with $name', async ({ how }) => {
  const shown = [ownMessage('second', 'Second request'), ...replies]
  let loaded = false
  const load = vi.fn(() => {
    loaded = true
    return Promise.resolve(null)
  })
  await render({
    messages: shown,
    ownMessageSource: listSource(shown, [], {
      latest: [],
      complete: false,
      read: () => ({
        entries: loaded ? ownEntries(shown, 100, 0) : [],
        complete: loaded,
        gap: null,
      }),
      load,
    }),
  })
  await scrollTo(second, 'bottom', -1)
  await askForNext(how)

  const actual = () => ({
    loads: load.mock.calls.length,
    fromBottom: fromBottom(),
  })
  expect(actual()).toEqual({ loads: 1, fromBottom: 0 })
})

it.each([
  {
    name: 'a scroll',
    start: () => Promise.resolve(),
    change: () => scrollTo(second, 'bottom', -1),
    expected: { before: true, after: false },
  },
  {
    name: 'a message that grows',
    // A scroll of yours near the bottom stops following the latest.
    start: async () => {
      find('.conversation-scroll').dispatchEvent(
        new WheelEvent('wheel', { deltaY: -1 }),
      )
      await scrollUp(10)
    },
    change: async () => {
      find('.conversation-scroll > :last-child').style.paddingBottom = '200px'
      await nextFrames()
    },
    expected: { before: true, after: false },
  },
  {
    name: 'a taller conversation',
    start: () => scrollUp(100),
    change: async () => {
      container.style.height = '800px'
      await nextFrames()
    },
    expected: { before: false, after: true },
  },
])(
  'updates whether ↓ is disabled on $name',
  async ({ start, change, expected }) => {
    await render({ ownMessageSource: listSource(messages, []) })
    await start()
    const before = isDisabled(nextArrow)
    await change()

    const actual = () => ({ before, after: isDisabled(nextArrow) })
    expect(actual()).toEqual(expected)
  },
)

it.each([
  {
    name: 'replies arrive',
    change: (ownMessageSource: OwnMessageSource) =>
      render({ messages: [...messages, ...replies], ownMessageSource }),
  },
  {
    name: 'the last reply grows',
    change: async () => {
      find('.conversation-scroll > :last-child').style.paddingBottom = '200px'
      await nextFrames()
    },
  },
])('never enables ↓ at the latest while $name', async ({ change }) => {
  const ownMessageSource = listSource(messages, [])
  await render({ ownMessageSource })
  let enabled = false
  const observer = new MutationObserver(() => {
    enabled ||= !isDisabled(nextArrow)
  })
  observer.observe(container, {
    attributes: true,
    attributeFilter: ['aria-disabled'],
    subtree: true,
  })

  await change(ownMessageSource)
  observer.disconnect()

  const actual = () => ({ enabled, fromBottom: fromBottom() })
  expect(actual()).toEqual({ enabled: false, fromBottom: 0 })
})

it('hands the focus to the conversation when the band goes away', async () => {
  await render()
  find(go).focus()
  await scrollTo(first, 'top', 10)

  expect(document.activeElement === find('.conversation-scroll')).toEqual(true)
})

// Your messages in a conversation of 141 messages, two of them in a row twice.
const ownTexts = new Map([
  [0, 'First request'],
  [30, 'Second request'],
  [31, 'Third request'],
  [100, 'Fourth request'],
  [101, 'Fifth request'],
])

// The page of that conversation from `start` to `end`.
function page(start: number, end: number) {
  return {
    messages: Array.from({ length: end - start }, (_, offset): ChatItem => {
      const position = start + offset
      const text = ownTexts.get(position)
      return text === undefined
        ? {
            type: 'assistant',
            id: `reply-${String(position)}`,
            text: 'A reply.',
          }
        : ownMessage(`own-${String(position)}`, text)
    }),
    backgroundTasks: [],
    epoch: 'sample-epoch',
    start,
    total: 141,
    newerCount: 141 - end,
    hasUnansweredProposal: false,
    activeQuestionIndex: null,
  }
}

it.each([
  { name: 'on the desktop', isMobile: false, underBand: 50, atStart: 57 },
  { name: 'on the iPhone', isMobile: true, underBand: 58, atStart: 47 },
])(
  'steps back through messages that are not loaded $name',
  async ({ isMobile, underBand, atStart }) => {
    vi.stubGlobal('IntersectionObserver', undefined)
    vi.stubGlobal(
      'fetch',
      vi.fn((input: RequestInfo | URL) => {
        const url = input instanceof Request ? input.url : String(input)
        // Pages read while scrolling never arrive, so that positions stay.
        if (url.includes('&limit=')) {
          return new Promise<Response>(() => undefined)
        }
        const body = url.includes('/own-messages?')
          ? {
              count: 97,
              messages: [0, 30, 31].map((index) => ({
                id: `own-${String(index)}`,
                index,
                timestamp,
                text: ownTexts.get(index),
              })),
            }
          : url.includes('around=own-31')
            ? page(11, 52)
            : url.includes('around=own-0')
              ? page(0, 21)
              : url.includes('/messages?')
                ? page(97, 141)
                : {}
        return Promise.resolve(new Response(JSON.stringify(body)))
      }),
    )
    root = createRoot(container)
    act(() => {
      root?.render(
        <SessionOperationProvider>
          <ConversationPane
            isMobile={isMobile}
            session={session}
            refreshKey={0}
            sessionTreeRefreshKey={0}
            onSelectSession={() => undefined}
          />
        </SessionOperationProvider>,
      )
    })
    // Where the message moved to is, and what the band shows with it.
    const movedTo = async (position: number, text: string | undefined) => {
      const selector = `[data-message-id="own-${String(position)}"]`
      for (let frame = 0; frame < 100; frame += 1) {
        await nextFrames()
        if (
          band()?.[1] === text &&
          container.querySelector(
            `${selector}[data-conversation-message-highlighted], ${selector}[data-own-message-highlighted]`,
          ) !== null
        ) {
          break
        }
      }
      return { top: topOf(selector), band: band()?.[1] }
    }
    for (let frame = 0; frame < 100 && band() === null; frame += 1) {
      await nextFrames()
    }

    const latest = band()?.[1]
    await press(previousArrow)
    const fourth = await movedTo(100, 'Third request')
    await press(previousArrow)
    const thirdMove = await movedTo(31, 'Second request')
    await press(previousArrow)
    const secondMove = await movedTo(30, 'First request')
    await press(nextArrow)
    const forth = await movedTo(31, 'Second request')
    await press(previousArrow)
    await movedTo(30, 'First request')
    await press(previousArrow)
    const firstMove = await movedTo(0, undefined)

    const actual = () => ({
      latest,
      fourth,
      thirdMove,
      secondMove,
      forth,
      firstMove,
    })
    expect(actual()).toEqual({
      latest: 'Fifth request',
      fourth: { top: underBand, band: 'Third request' },
      thirdMove: { top: underBand, band: 'Second request' },
      secondMove: { top: underBand, band: 'First request' },
      forth: { top: underBand, band: 'Second request' },
      firstMove: { top: atStart, band: undefined },
    })
  },
)

it('hides while the iPhone keyboard is open', async () => {
  await render({ isMobile: true })
  const reading = band()
  const reply = find('textarea[aria-label="Message"]')
  act(() => {
    reply.focus()
  })
  await nextFrames()
  const typing = band()
  act(() => {
    reply.blur()
  })
  await nextFrames()

  const actual = () => ({ reading, typing, after: band() })
  expect(actual()).toEqual({
    reading: secondBand,
    typing: null,
    after: secondBand,
  })
})

it('keeps the missing link notice below the band', async () => {
  await render({ linkedMessageMissing: true })

  expect(
    find('.conversation-link-missing-notice').getBoundingClientRect().top >=
      find('.own-message-band').getBoundingClientRect().bottom,
  ).toEqual(true)
})

it('scrolls a focused link out from under the band', async () => {
  await render()
  const link = 'a[href="https://example.com"]'
  await scrollTo(link, 'top', 10)
  act(() => {
    find(link).focus()
  })
  await nextFrames()

  expect(
    find(link).getBoundingClientRect().top >=
      find('.own-message-band').getBoundingClientRect().bottom - 1,
  ).toEqual(true)
})

it('hides while the iPhone keyboard is open for a card', async () => {
  await render({
    isMobile: true,
    messages: [
      ...messages,
      {
        type: 'todo',
        seq: 8,
        title: 'Sample task',
        detail: null,
        completed: false,
        resolution: null,
        comment: null,
      },
    ],
  })
  const reading = band()
  act(() => {
    find('.chat-todo-comment').focus()
  })
  await nextFrames()

  const actual = () => ({
    reading,
    keyboard: find('.conversation-pane').dataset['keyboard'],
    typing: band(),
  })
  expect(actual()).toEqual({
    reading: secondBand,
    keyboard: 'card',
    typing: null,
  })
})

it('follows a message that grows and shrinks without a scroll', async () => {
  await render()
  find('.conversation-scroll').style.overflowAnchor = 'none'
  await scrollTo(second, 'bottom', -1)
  const before = band()
  const message = find(second)
  act(() => {
    message.style.height = `${String(message.offsetHeight + 40)}px`
  })
  await nextFrames()
  const grown = band()
  act(() => {
    message.style.height = ''
  })
  await nextFrames()

  const actual = () => ({ before, grown, shrunk: band() })
  expect(actual()).toEqual({
    before: secondBand,
    grown: null,
    shrunk: secondBand,
  })
})

it('covers nothing of a message folded again', async () => {
  const long = Array.from(
    { length: 30 },
    (_, index) => `Sample line ${String(index + 1)}`,
  ).join('\n\n')
  await render({
    messages: [
      ownMessage('first', 'First request'),
      ...replies,
      ownMessage('second', long),
      ...replies,
    ],
  })
  const toggle = `${second} .folded-user-text-toggle`
  act(() => {
    find(toggle).click()
  })
  await nextFrames()
  await scrollTo(second, 'bottom', 300)
  act(() => {
    find(toggle).click()
  })
  await nextFrames()

  const actual = () => ({
    atTop:
      Math.abs(
        find(second).getBoundingClientRect().top -
          find('.conversation-scroll').getBoundingClientRect().top,
      ) < 1,
    band: band(),
  })
  expect(actual()).toEqual({ atTop: true, band: null })
})

// What a press at the middle height of the band, at `x`, lands on.
function atBandHeight(x: number) {
  const box = find('.own-message-band').getBoundingClientRect()
  return document.elementFromPoint(x, box.top + box.height / 2)
}

it('stays under the menu of the header', async () => {
  // The header has no menu without an action to put in it.
  await render({ onClose: () => undefined })
  await act(async () => {
    await userEvent.click(find('.conversation-more'))
  })
  await nextFrames()
  const menu = document.querySelector<HTMLElement>('.conversation-actions-menu')
  if (menu === null) throw new Error('Missing the header menu')
  // Long enough to reach over the band, however tall the header is.
  menu.style.minHeight = '300px'
  await nextFrames()
  const box = menu.getBoundingClientRect()
  const bandBox = find('.own-message-band').getBoundingClientRect()

  const actual = () => ({
    reachesBand: box.top < bandBox.top && box.bottom > bandBox.bottom,
    onTop:
      atBandHeight(box.left + box.width / 2)?.closest(
        '.conversation-actions-menu',
      ) === menu,
  })
  expect(actual()).toEqual({ reachesBand: true, onTop: true })
})

it('stays under the pending cards that cover the conversation', async () => {
  container.style.height = '400px'
  await render({
    pendingDescendantCards: [
      sampleTodo(session, 1, { detail: 'Sample detail\n\n'.repeat(60) }),
    ],
  })
  act(() => {
    find('.pending-cards-line').click()
  })
  await nextFrames()

  expect(atBandHeight(200)?.closest('.pending-cards') != null).toEqual(true)
})
