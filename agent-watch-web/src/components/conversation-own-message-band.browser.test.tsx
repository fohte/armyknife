import '#index.css'

import { act, type ComponentProps } from 'react'
import { createRoot, type Root } from 'react-dom/client'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'

import { ConversationPaneView } from '#components/conversation-pane-view'
import { sessionWaitingForCritReview } from '#components/pending-cards-fixtures.test'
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
  await scrollTo('.conversation-message-gap', 'bottom', -1)

  const actual = () => ({ beforeGap, pastGap: band() })
  expect(actual()).toEqual({
    beforeGap: firstBand,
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

it('scrolls the conversation by the wheel over the band', async () => {
  await render()
  const scroll = find('.conversation-scroll')
  const before = scroll.scrollTop
  act(() => {
    find('.own-message-band').dispatchEvent(
      new WheelEvent('wheel', { bubbles: true, deltaY: -100 }),
    )
  })
  await nextFrames()

  expect(Math.round(before - scroll.scrollTop)).toEqual(100)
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
  expect(actual()).toEqual({ offCenter: 0, band: null, focused: true })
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
