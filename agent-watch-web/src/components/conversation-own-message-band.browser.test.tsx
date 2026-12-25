import '#index.css'

import { act, type ComponentProps } from 'react'
import { createRoot, type Root } from 'react-dom/client'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import { userEvent } from 'vitest/browser'

import { ConversationPaneView } from '#components/conversation-pane-view'
import {
  sampleTodo,
  sessionWaitingForCritReview,
} from '#components/pending-cards-fixtures.test'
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

it('brings your message to the middle when the band is pressed', async () => {
  await render()
  await scrollTo(second, 'bottom', -1)
  act(() => {
    find('.own-message-band button').click()
  })
  await nextFrames()
  const middle = (selector: string) => {
    const box = find(selector).getBoundingClientRect()
    return box.top + box.height / 2
  }

  const actual = () => ({
    offCenter: Math.round(
      Math.abs(middle(second) - middle('.conversation-scroll')) / 2,
    ),
    band: band(),
    focused: document.activeElement === find('.conversation-scroll'),
  })
  // The message before it is now the hidden one.
  expect(actual()).toEqual({ offCenter: 0, band: firstBand, focused: true })
})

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
