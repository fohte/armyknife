import '#index.css'

import { act, type ComponentProps } from 'react'
import { createRoot, type Root } from 'react-dom/client'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import { userEvent } from 'vitest/browser'

import { ConversationPaneView } from '#components/conversation-pane-view'
import { ownEntries } from '#components/own-message-list'
import {
  sampleTodo,
  sessionWaitingForCritReview,
} from '#components/pending-cards-fixtures.test'
import type { OwnMessageSource } from '#components/use-own-message-move'
import type { ChatItem, Session, SessionActions } from '#types'

const PANE_HEIGHT = 600

let container: HTMLDivElement
let root: Root | null = null

// Drafts stay in memory past a test, keyed by the session.
let session: Session
let sessionCount = 0

function sampleSession(id: string): Session {
  return sessionWaitingForCritReview(id, {
    ancestorSessionIds: [],
    isWaitingForCritReview: false,
  })
}

const actions: SessionActions = {
  message: true,
  answerQuestion: true,
  permission: { approve: true, reject: true },
  interrupt: true,
  openInTerminal: true,
  rewind: false,
}

function sampleMessages(from: number, count: number): ChatItem[] {
  return Array.from({ length: count }, (_, index): ChatItem => ({
    type: 'assistant',
    text: `Sample message ${String(from + index)}`,
  }))
}

const messages = sampleMessages(30, 60)

beforeEach(() => {
  sessionCount += 1
  session = sampleSession(`reading-session-${String(sessionCount)}`)
  vi.stubGlobal('IS_REACT_ACT_ENVIRONMENT', true)
  vi.stubGlobal(
    'fetch',
    vi.fn(() => Promise.resolve(new Response('{}'))),
  )
  container = document.createElement('div')
  container.style.cssText = `display:flex;flex-direction:column;width:390px;height:${String(PANE_HEIGHT)}px`
  document.body.append(container)
})

afterEach(() => {
  act(() => root?.unmount())
  root = null
  container.remove()
  window.getSelection()?.removeAllRanges()
  window.localStorage.clear()
  vi.unstubAllGlobals()
  vi.restoreAllMocks()
})

async function nextFrames() {
  // A scroll or a change of size is heard in one frame and measured in the next.
  for (let frame = 0; frame < 3; frame += 1) {
    await act(async () => {
      await new Promise((resolve) => window.requestAnimationFrame(resolve))
    })
  }
}

// Ends the motion of the bars.
async function settle() {
  for (let round = 0; round < 2; round += 1) {
    await nextFrames()
    act(() => {
      for (const animation of document.getAnimations()) {
        if (animation instanceof CSSTransition) animation.finish()
      }
    })
  }
  await nextFrames()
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
        actions={actions}
        isMobile
        loading={false}
        error={null}
        onAction={() => Promise.resolve(true)}
        onSelectSession={() => undefined}
        onBack={() => undefined}
        {...overrides}
      />,
    )
  })
  await settle()
}

function find(selector: string): HTMLElement {
  const element = container.querySelector<HTMLElement>(selector)
  if (element === null) throw new Error(`Missing element: ${selector}`)
  return element
}

const box = (selector: string) => find(selector).getBoundingClientRect()
const scrollElement = () => find('.conversation-scroll')

function maxScrollTop() {
  const scroll = scrollElement()
  return scroll.scrollHeight - scroll.clientHeight
}

// Whether the header and the reply box are on the screen.
function bars() {
  const pane = box('.conversation-pane')
  const header = box('.conversation-header').bottom > pane.top + 1
  const composer = box('.conversation-composer').top < pane.bottom - 1
  if (header && composer) return 'shown'
  return header || composer ? 'partly' : 'hidden'
}

// A move the page makes.
async function jumpTo(scrollTop: number) {
  act(() => {
    scrollElement().scrollTop = scrollTop
  })
  await settle()
}

// A touch that moves the conversation by each step in turn, the later ones as
// its momentum.
async function userScroll(...steps: number[]) {
  touch()
  for (const step of steps) await scrollBy(step)
  await settle()
}

function touch() {
  act(() => {
    scrollElement().dispatchEvent(
      new TouchEvent('touchmove', { bubbles: true }),
    )
  })
}

async function scrollBy(step: number) {
  act(() => {
    scrollElement().scrollTop += step
  })
  await nextFrames()
}

// Renders in the middle of the conversation, and scrolls down to hide the bars.
async function renderHidden(
  overrides: Partial<ComponentProps<typeof ConversationPaneView>> = {},
) {
  await render(overrides)
  await jumpTo(500)
  await userScroll(40)
}

it('gives the whole screen to the conversation, keeping its scroll position', async () => {
  await render()
  await jumpTo(500)
  await userScroll(11)

  const pane = box('.conversation-pane')
  const result = () => ({
    bars: bars(),
    conversationHeight: scrollElement().clientHeight,
    scrollTop: scrollElement().scrollTop,
    latestButtonOnScreen:
      box('.conversation-back-to-latest').bottom <= pane.bottom,
    motion: getComputedStyle(find('.conversation-header')).transitionDuration,
  })

  expect(result()).toEqual({
    bars: 'hidden',
    conversationHeight: PANE_HEIGHT,
    scrollTop: 511,
    latestButtonOnScreen: true,
    motion: '0.22s',
  })
})

it.each([
  ['10px down', [10], 'shown'],
  ['more than 10px down', [11], 'hidden'],
  ['small moves down', [6, 6], 'hidden'],
  ['down from the highest place', [-100, 11], 'hidden'],
  ['23px up while hidden', [40, -23], 'hidden'],
  ['24px up while hidden', [40, -24], 'shown'],
  ['up from the lowest place', [40, 100, -24], 'shown'],
])('after the user scrolls %s, the bars are %s', async (_, steps, expected) => {
  await render()
  await jumpTo(500)
  await userScroll(...steps)

  expect(bars()).toBe(expected)
})

it.each([
  ['the start', () => 0],
  ['the end', maxScrollTop],
])('shows the bars on arriving at %s', async (_, position) => {
  await renderHidden()
  await jumpTo(position())

  expect(bars()).toBe('shown')
})

it('shows the bars as the content shrinks to the end', async () => {
  await renderHidden()
  await render({ messages: messages.slice(0, 10) })

  expect(bars()).toBe('shown')
})

it.each([
  ['near the start', () => 0],
  // What hiding gains is less than 300px, and more than 100px.
  ['closer to the end than what hiding gains', () => maxScrollTop() - 100],
])('does not hide as the user scrolls down %s', async (_, from) => {
  await render()
  await jumpTo(from())
  await userScroll(20)

  // A hide undone on arriving at an end leaves the attribute behind.
  expect(find('.conversation-pane').dataset['reading']).toBeUndefined()
})

it('hides as the user scrolls down further from the end than that', async () => {
  await render()
  await jumpTo(maxScrollTop() - 300)
  await userScroll(20)

  expect(bars()).toBe('hidden')
})

it.each([
  ['down', 200],
  ['up', -200],
])('a move of the page %s leaves the bars shown', async (_, step) => {
  await render()
  await jumpTo(500)
  await jumpTo(500 + step)

  expect(bars()).toBe('shown')
})

it.each([
  [
    'a press',
    () => {
      scrollElement().click()
      return Promise.resolve()
    },
  ],
  [
    'a link opening a message',
    () =>
      render({
        linkedMessage: { id: 'sample-linked', onConsumed: () => undefined },
      }),
  ],
])('after %s, a move of the page changes nothing', async (_, interrupt) => {
  await renderHidden()
  await act(interrupt)
  await jumpTo(300)

  expect(bars()).toBe('hidden')
})

it('does not count older messages added above as a scroll down', async () => {
  const onLoadOlder = vi.fn()
  await render({ start: 30, onLoadOlder })
  await jumpTo(150)
  await userScroll(-100)
  await render({
    start: 0,
    messages: [...sampleMessages(0, 30), ...messages],
    onLoadOlder,
  })

  const result = () => ({
    loads: onLoadOlder.mock.calls.length,
    restored: scrollElement().scrollTop > 500,
    bars: bars(),
  })

  expect(result()).toEqual({ loads: 1, restored: true, bars: 'shown' })
})

it('returns to the latest from the button, with the bars', async () => {
  await renderHidden()
  await act(async () => {
    await userEvent.click(find('.conversation-back-to-latest'))
  })
  await settle()

  expect(bars()).toBe('shown')
})

it('closes the waiting list as it hides', async () => {
  await render({
    pendingDescendantCards: [1, 2, 3].map((seq) => sampleTodo(session, seq)),
  })
  await jumpTo(500)
  await act(async () => {
    await userEvent.click(find('.pending-cards-line'))
  })
  await userScroll(11)

  const result = () => ({
    bars: bars(),
    list: container.querySelector('.pending-cards-panel'),
  })

  expect(result()).toEqual({ bars: 'hidden', list: null })
})

it.each([
  ['the header', '.mobile-conversation-back'],
  ['the waiting line', '.pending-cards-line'],
])('shows the bars at once as the focus moves to %s', async (_, selector) => {
  await renderHidden({ pendingDescendantCards: [sampleTodo(session, 1)] })
  act(() => {
    find(selector).focus()
  })

  expect(bars()).toBe('shown')
})

it('stays shown while the reply is typed, and counts anew after', async () => {
  await renderHidden()
  const state = () => ({
    keyboard: find('.conversation-pane').dataset['keyboard'],
    reading: find('.conversation-pane').dataset['reading'],
  })

  act(() => {
    find('.conversation-composer textarea').focus()
  })
  await userScroll(40)
  const typing = state()
  act(() => {
    find('.conversation-composer textarea').blur()
  })
  await settle()
  const closed = state()
  await userScroll(40)

  const states = () => [typing, closed, state()]

  expect(states()).toEqual([
    { keyboard: 'reply', reading: undefined },
    { keyboard: undefined, reading: undefined },
    { keyboard: undefined, reading: 'true' },
  ])
})

it('does not hide while a field of the header is focused', async () => {
  await render()
  await jumpTo(500)
  const field = document.createElement('input')
  act(() => {
    find('.conversation-header').append(field)
    field.focus()
  })
  await userScroll(40)
  const shown = bars()
  field.remove()

  expect(shown).toBe('shown')
})

it('opens the reply to quote a selection made while hidden', async () => {
  await renderHidden()
  const message = Array.from(
    container.querySelectorAll('.chat-assistant-message p'),
  )[30]
  if (message === undefined) throw new Error('Missing message')
  await act(async () => {
    window.getSelection()?.selectAllChildren(message)
    await Promise.resolve()
  })
  await nextFrames()
  await act(async () => {
    await userEvent.click(find('.conversation-selection-reply button'))
  })
  await settle()

  const result = () => ({
    focused: document.activeElement === find('.conversation-composer textarea'),
    reading: find('.conversation-pane').dataset['reading'],
  })

  expect(result()).toEqual({ focused: true, reading: undefined })
})

it.each([
  ['an error', () => ({ error: 'Sample error' }), 'shown'],
  ['another tab', () => ({ activeSessionTabId: 'sample-tab' }), 'shown'],
  ['a waiting item asked for', () => ({ requestedCardKey: 'sample' }), 'shown'],
  [
    'another session',
    () => ({ session: sampleSession(`${session.id}-other`) }),
    'shown',
  ],
])('%s shows the bars', async (_, overrides, expected) => {
  await renderHidden()
  await render(overrides())

  expect(bars()).toBe(expected)
})

it.each([
  ['an error', { error: 'Sample error' }],
  ['a waiting item asked for', { requestedCardKey: 'sample' }],
])('keeps the bars while scrolling down with %s', async (_, overrides) => {
  await render(overrides)
  await jumpTo(500)
  await userScroll(40)

  expect(bars()).toBe('shown')
})

it('keeps the bars on a wide screen', async () => {
  await render({ isMobile: false })
  await jumpTo(500)
  await userScroll(40)

  const result = () => ({
    bars: bars(),
    reading: find('.conversation-pane').dataset['reading'],
  })

  expect(result()).toEqual({ bars: 'shown', reading: undefined })
})

it('counts momentum that goes on past a second as a scroll of the user', async () => {
  const realNow = performance.now.bind(performance)
  let elapsed = 0
  vi.spyOn(performance, 'now').mockImplementation(() => realNow() + elapsed)
  await render()
  await jumpTo(500)

  touch()
  for (let step = 0; step < 3; step += 1) {
    elapsed += 600
    await scrollBy(4)
  }
  await settle()

  expect(bars()).toBe('hidden')
})

it('stays shown as a new message arrives while following the latest', async () => {
  await render()
  touch()
  await render({ messages: [...messages, ...sampleMessages(90, 3)] })

  const result = () => ({
    fromEnd: Math.round(maxScrollTop() - scrollElement().scrollTop),
    reading: find('.conversation-pane').dataset['reading'],
  })

  expect(result()).toEqual({ fromEnd: 0, reading: undefined })
})

// The scroll position that puts the element at the top of the conversation.
function positionOf(selector: string) {
  return (
    scrollElement().scrollTop +
    find(selector).getBoundingClientRect().top -
    scrollElement().getBoundingClientRect().top
  )
}

function ownMessage(id: string): ChatItem {
  return { type: 'user', id: `${session.id}-${id}`, text: `Sample ${id}` }
}

// Without a source, the arrows of the band have no message of yours to go to.
function ownSource(list: ChatItem[]): OwnMessageSource {
  const latest = ownEntries(list, 0, 0)
  return {
    sessionId: session.id,
    head: 0,
    prefix: [],
    latest,
    complete: true,
    gap: null,
    read: () => ({ entries: latest, complete: true, gap: null }),
    load: () => Promise.resolve(null),
    open: () => undefined,
    cancel: () => undefined,
    opening: false,
    linkOpening: false,
    interruptions: { current: 0 },
    setError: () => undefined,
  }
}

it.each([
  // Below both of your messages, hidden by the scroll, then up to the first.
  ['Previous', 'hidden', 100, 40, 'first'],
  // Between your messages, with too small a scroll to hide, then down.
  ['Next', 'shown', -300, 5, 'second'],
])(
  'the %s arrow of the band leaves the bars %s',
  async (arrow, expected, fromSecond, step, target) => {
    const list = [
      ...sampleMessages(0, 10),
      ownMessage('first'),
      ...sampleMessages(10, 25),
      ownMessage('second'),
      ...sampleMessages(35, 40),
    ]
    await render({ messages: list, ownMessageSource: ownSource(list) })
    await jumpTo(
      positionOf(`[data-message-id="${session.id}-second"]`) + fromSecond,
    )
    await userScroll(step)
    await act(async () => {
      find(`[aria-label="${arrow} message of mine"]`).click()
      await Promise.resolve()
    })
    await settle()

    const result = () => ({
      movedTo: find('[data-own-message-highlighted]').dataset['messageId'],
      bars: bars(),
    })

    expect(result()).toEqual({
      movedTo: `${session.id}-${target}`,
      bars: expected,
    })
  },
)

// Long enough to be folded, and short enough to leave messages below on screen
// when opened.
function longMessage(): ChatItem {
  return {
    type: 'user',
    id: `${session.id}-long`,
    text: Array.from(
      { length: 14 },
      (_, index) => `Sample line ${String(index + 1)}`,
    ).join('\n'),
  }
}

// Renders with the long message just below the top of the conversation, where
// folding it does not scroll, and returns that position.
async function renderAtLongMessage() {
  await render({
    messages: [
      ...sampleMessages(0, 10),
      longMessage(),
      ...sampleMessages(10, 40),
    ],
  })
  const position = positionOf('.chat-user-group') - 8
  await jumpTo(position)
  return position
}

async function toggleLongMessage() {
  act(() => {
    find('.folded-user-text-toggle').click()
  })
  await settle()
}

it('does not count a message opened above as a scroll up', async () => {
  await renderAtLongMessage()
  await userScroll(11)
  await toggleLongMessage()
  await userScroll(5)

  expect(bars()).toBe('hidden')
})

it('does not count a message folded above as a scroll down', async () => {
  const position = await renderAtLongMessage()
  await toggleLongMessage()
  // A move, so that the position is measured with the message opened.
  await jumpTo(0)
  await jumpTo(position)
  await toggleLongMessage()
  await userScroll(-5)

  expect(find('.conversation-pane').dataset['reading']).toBeUndefined()
})
