import '#index.css'

import { act, type ComponentProps } from 'react'
import { createRoot, type Root } from 'react-dom/client'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import { userEvent } from 'vitest/browser'

import { ConversationPaneView } from '#components/conversation-pane-view'
import { MarkdownSessionLinksProvider } from '#components/markdown-session-links'
import { sessionWaitingForCritReview } from '#components/pending-cards-fixtures.test'
import type { ChatItem, Session } from '#types'

let container: HTMLDivElement
let root: Root | null = null

// Drafts stay in memory past a test, keyed by the session, so each test has its
// own session.
let session: Session
let sessionCount = 0

const messages: ChatItem[] = Array.from(
  { length: 40 },
  (_, index): ChatItem => ({
    type: 'assistant',
    id: `fixture-message-${String(index)}`,
    text: `Sample message ${String(index)}`,
  }),
)

beforeEach(() => {
  sessionCount += 1
  session = sessionWaitingForCritReview(
    `fixture-latest-key-${String(sessionCount)}`,
    {
      category: 'in_progress',
      engine: 'claude',
      ancestorSessionIds: [],
      isWaitingForCritReview: false,
    },
  )
  vi.stubGlobal('IS_REACT_ACT_ENVIRONMENT', true)
  vi.stubGlobal(
    'fetch',
    vi.fn(() => Promise.resolve(new Response('{}'))),
  )
  container = document.createElement('div')
  container.style.cssText =
    'display:flex;flex-direction:column;width:800px;height:500px'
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
  const onBackToLatest = vi.fn()
  act(() => {
    root?.render(
      <MarkdownSessionLinksProvider sessions={[]} isMobile={false}>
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
          onBackToLatest={onBackToLatest}
          onAction={() => Promise.resolve(true)}
          onSelectSession={() => undefined}
          {...overrides}
        />
      </MarkdownSessionLinksProvider>,
    )
  })
  await nextFrames()
  return onBackToLatest
}

const olderRange: Partial<ComponentProps<typeof ConversationPaneView>> = {
  linkedWindow: true,
  linkedWindowMessages: messages,
  messages: [],
  latestStart: 100,
}

function find(selector: string): HTMLElement {
  const element = container.querySelector<HTMLElement>(selector)
  if (element === null) throw new Error(`Missing element: ${selector}`)
  return element
}

const conversation = () => find('.conversation-scroll')

function distanceFromBottom() {
  const scroll = conversation()
  return Math.round(
    scroll.scrollHeight - scroll.scrollTop - scroll.clientHeight,
  )
}

async function scrollUp() {
  act(() => {
    conversation().scrollTop = 0
    conversation().dispatchEvent(new Event('scroll'))
  })
  await nextFrames()
}

async function press(
  target: EventTarget,
  key: string,
  options: KeyboardEventInit = { metaKey: true },
) {
  const event = new KeyboardEvent('keydown', {
    key,
    bubbles: true,
    cancelable: true,
    ...options,
  })
  act(() => {
    target.dispatchEvent(event)
  })
  await nextFrames()
  return event
}

async function outcome(
  onBackToLatest: ReturnType<typeof vi.fn>,
  pressKey: () => Promise<KeyboardEvent>,
) {
  const before = conversation().scrollTop
  const event = await pressKey()
  return {
    taken: event.defaultPrevented,
    moved: conversation().scrollTop !== before,
    distanceFromBottom: distanceFromBottom(),
    backToLatestCalls: onBackToLatest.mock.calls.length,
  }
}

const wentToLatest = {
  taken: true,
  moved: true,
  distanceFromBottom: 0,
  backToLatestCalls: 1,
}

const leftToTheBrowser = {
  taken: false,
  moved: false,
  backToLatestCalls: 0,
}

it.each([
  { name: 'an older range scrolled up', props: olderRange },
  { name: 'the loaded messages scrolled up', props: {} },
])('goes to the latest on Cmd+Down from $name', async ({ props }) => {
  const onBackToLatest = await render(props)
  await scrollUp()

  expect(
    await outcome(onBackToLatest, () => press(window, 'ArrowDown')),
  ).toEqual(wentToLatest)
})

it('closes an older range on Cmd+Down at its bottom', async () => {
  const onBackToLatest = await render(olderRange)

  expect(
    await outcome(onBackToLatest, () => press(window, 'ArrowDown')),
  ).toEqual({ ...wentToLatest, moved: false })
})

it('goes to the latest on Cmd+Down in an empty reply', async () => {
  const onBackToLatest = await render()
  await scrollUp()
  const reply = find('textarea')
  act(() => {
    reply.focus()
  })

  expect(
    await outcome(onBackToLatest, () => press(reply, 'ArrowDown')),
  ).toEqual(wentToLatest)
})

it.each(['radio', 'checkbox'])(
  'goes to the latest on Cmd+Down on a focused %s',
  async (type) => {
    const onBackToLatest = await render()
    await scrollUp()
    const input = document.createElement('input')
    input.type = type
    container.append(input)
    act(() => {
      input.focus()
    })

    expect(
      await outcome(onBackToLatest, () => press(input, 'ArrowDown')),
    ).toEqual(wentToLatest)
  },
)

it('leaves Cmd+Down to the browser at the latest message', async () => {
  const onBackToLatest = await render()

  expect(
    await outcome(onBackToLatest, () => press(window, 'ArrowDown')),
  ).toEqual({ ...leftToTheBrowser, distanceFromBottom: 0 })
})

it.each([
  { name: 'Cmd+Up', key: 'ArrowUp', options: { metaKey: true } },
  { name: 'Down alone', key: 'ArrowDown', options: {} },
  {
    name: 'Cmd+Shift+Down',
    key: 'ArrowDown',
    options: { metaKey: true, shiftKey: true },
  },
  {
    name: 'Cmd+Option+Down',
    key: 'ArrowDown',
    options: { metaKey: true, altKey: true },
  },
  {
    name: 'Cmd+Ctrl+Down',
    key: 'ArrowDown',
    options: { metaKey: true, ctrlKey: true },
  },
])('leaves $name to the browser', async ({ key, options }) => {
  const onBackToLatest = await render(olderRange)
  await scrollUp()
  const distance = distanceFromBottom()

  expect(
    await outcome(onBackToLatest, () => press(window, key, options)),
  ).toEqual({ ...leftToTheBrowser, distanceFromBottom: distance })
})

it.each([
  {
    name: 'an element marked as modal',
    open: () => {
      const modal = document.createElement('div')
      modal.setAttribute('aria-modal', 'true')
      container.append(modal)
    },
  },
  {
    name: 'a modal dialog without the mark',
    open: () => {
      const dialog = document.createElement('dialog')
      container.append(dialog)
      dialog.showModal()
    },
  },
])('leaves Cmd+Down to $name', async ({ open }) => {
  const onBackToLatest = await render(olderRange)
  await scrollUp()
  const distance = distanceFromBottom()
  open()

  expect(
    await outcome(onBackToLatest, () => press(window, 'ArrowDown')),
  ).toEqual({ ...leftToTheBrowser, distanceFromBottom: distance })
})

it('leaves Cmd+Down to the browser in a reply with a draft', async () => {
  const onBackToLatest = await render(olderRange)
  await scrollUp()
  const reply = find('textarea')
  await act(async () => {
    await userEvent.fill(reply, 'Sample draft')
  })
  await nextFrames()
  const distance = distanceFromBottom()

  expect(
    await outcome(onBackToLatest, () => press(reply, 'ArrowDown')),
  ).toEqual({ ...leftToTheBrowser, distanceFromBottom: distance })
})

it.each([
  { name: 'on a phone', props: { isMobile: true } },
  {
    name: 'on another tab',
    props: {
      activeSessionTabId: 'sample',
      visitedSessionTabIds: new Set(['conversation', 'sample']),
      sessionTabs: [
        { id: 'conversation', label: 'Conversation' },
        { id: 'sample', label: 'Sample' },
      ],
      sessionTabPanels: [{ id: 'sample', content: null }],
    },
  },
])('does not take Cmd+Down $name', async ({ props }) => {
  const onBackToLatest = await render({ ...olderRange, ...props })

  const event = await press(window, 'ArrowDown')

  const actual = () => ({
    taken: event.defaultPrevented,
    backToLatestCalls: onBackToLatest.mock.calls.length,
  })
  expect(actual()).toEqual({ taken: false, backToLatestCalls: 0 })
})
