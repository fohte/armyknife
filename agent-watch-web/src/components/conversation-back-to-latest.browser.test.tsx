import '#index.css'

import { act, type ComponentProps } from 'react'
import { createRoot, type Root } from 'react-dom/client'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import { userEvent } from 'vitest/browser'

import { ConversationPaneView } from '#components/conversation-pane-view'
import { sessionWaitingForCritReview } from '#components/pending-cards-fixtures.test'
import type { ChatItem, Session } from '#types'

let container: HTMLDivElement
let root: Root | null = null

// Drafts stay in memory past a test, keyed by the session.
let session: Session
let sessionCount = 0

function newSession(): Session {
  sessionCount += 1
  return sessionWaitingForCritReview(`latest-session-${String(sessionCount)}`, {
    isWaitingForCritReview: false,
  })
}

const replies = Array.from({ length: 40 }, (_, index): ChatItem => ({
  type: 'assistant',
  text: `Sample reply ${String(index)}`,
}))

const longReply: ChatItem = {
  type: 'assistant',
  text: Array.from({ length: 30 }, () => 'Sample paragraph').join('\n\n'),
}

beforeEach(() => {
  session = newSession()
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

const actions = {
  message: true,
  answerQuestion: true,
  permission: { approve: true, reject: true },
  interrupt: true,
  openInTerminal: true,
  rewind: false,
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
        messages={replies}
        actions={actions}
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

const scroller = () => find('.conversation-scroll')

function button() {
  return container.querySelector<HTMLButtonElement>(
    '.conversation-back-to-latest',
  )
}

const shown = () => button() !== null

const fromBottom = () =>
  scroller().scrollHeight - scroller().scrollTop - scroller().clientHeight

async function scrollUp(distance: number) {
  act(() => {
    const scroll = scroller()
    scroll.scrollTop = scroll.scrollHeight - scroll.clientHeight - distance
  })
  await nextFrames()
}

it('shows while reading loaded messages above the bottom, and returns to the latest', async () => {
  await render()
  const atLatest = shown()
  await scrollUp(20)
  const nearBottom = shown()
  await scrollUp(300)
  const above = {
    shown: shown(),
    label: button()?.getAttribute('aria-label'),
    title: button()?.getAttribute('title'),
  }
  await act(async () => userEvent.click(find('.conversation-back-to-latest')))
  await nextFrames()

  const actual = () => ({
    atLatest,
    nearBottom,
    above,
    afterPress: { shown: shown(), fromBottom: fromBottom() },
  })
  expect(actual()).toEqual({
    atLatest: false,
    nearBottom: false,
    above: {
      shown: true,
      label: 'Back to latest',
      title: null,
    },
    afterPress: { shown: false, fromBottom: 0 },
  })
})

it('does not show in a conversation too short to scroll', async () => {
  await render({ messages: replies.slice(0, 1) })

  expect(shown()).toEqual(false)
})

it('does not show at the bottom of a window opened from a link', async () => {
  await render({ linkedWindow: true })
  await scrollUp(300)
  const above = shown()
  await scrollUp(0)

  const actual = () => ({ above, atBottom: shown() })
  expect(actual()).toEqual({ above: true, atBottom: false })
})

it.each([
  {
    name: 'a reply arrives',
    change: () => render({ messages: [...replies, longReply] }),
  },
  {
    name: 'a message grows on its own',
    change: async () => {
      find('.conversation-scroll > :last-child').style.paddingBottom = '200px'
      await nextFrames()
    },
  },
  {
    name: 'the conversation gets shorter',
    change: async () => {
      container.style.height = '400px'
      await nextFrames()
    },
  },
])('never shows while following the latest when $name', async ({ change }) => {
  await render()
  let added = false
  const observer = new MutationObserver(() => {
    added ||= shown()
  })
  observer.observe(container, { childList: true, subtree: true })

  await change()
  observer.disconnect()

  const actual = () => ({ added, fromBottom: fromBottom() })
  expect(actual()).toEqual({ added: false, fromBottom: 0 })
})

it('stays, without moving the reader, when a message arrives', async () => {
  await render()
  await scrollUp(300)
  const before = scroller().scrollTop

  await render({ messages: [...replies, longReply] })

  const actual = () => ({
    shown: shown(),
    moved: scroller().scrollTop - before,
  })
  expect(actual()).toEqual({ shown: true, moved: 0 })
})

it.each([
  {
    name: 'the messages below are gone',
    change: () => render({ messages: replies.slice(0, 1) }),
  },
  {
    name: 'the conversation gets tall enough to reach the bottom',
    change: async () => {
      container.style.height = '900px'
      await nextFrames()
    },
  },
  {
    name: 'another session is opened',
    change: () => {
      session = newSession()
      return render({ messages: [...replies] })
    },
  },
])('hides when $name', async ({ change }) => {
  await render()
  await scrollUp(100)
  const before = shown()

  await change()

  const actual = () => ({ before, after: shown() })
  expect(actual()).toEqual({ before: true, after: false })
})

it('stays at the latest when an older page arrives after the press', async () => {
  const onLoadOlder = vi.fn()
  await render({ start: 1, onLoadOlder })
  act(() => {
    scroller().scrollTop = 0
  })
  await nextFrames()
  await render({ start: 1, onLoadOlder, loadingOlder: true })
  await act(async () => userEvent.click(find('.conversation-back-to-latest')))
  await nextFrames()

  await render({ start: 0, onLoadOlder, messages: [longReply, ...replies] })

  const actual = () => ({
    requests: onLoadOlder.mock.calls.length,
    shown: shown(),
    fromBottom: fromBottom(),
  })
  expect(actual()).toEqual({ requests: 1, shown: false, fromBottom: 0 })
})

const devices = [
  { device: 'PC', isMobile: false, size: 32 },
  { device: 'iPhone', isMobile: true, size: 44 },
]

it.each(devices)(
  'is a $size px square on the $device',
  async ({ isMobile, size }) => {
    await render({ isMobile })
    await scrollUp(300)
    const target = find('.conversation-back-to-latest')

    const actual = () => ({
      width: target.offsetWidth,
      height: target.offsetHeight,
    })
    expect(actual()).toEqual({ width: size, height: size })
  },
)

it.each(devices)(
  'hands the focus to the conversation when pressed on the $device',
  async ({ isMobile }) => {
    await render({ isMobile })
    await scrollUp(300)
    act(() => {
      find('.conversation-back-to-latest').focus()
    })

    await act(async () => userEvent.keyboard('{Enter}'))
    await nextFrames()

    const actual = () => ({
      shown: shown(),
      conversationFocused: document.activeElement === scroller(),
    })
    expect(actual()).toEqual({ shown: false, conversationFocused: true })
  },
)

const tooltip = () =>
  document.body.querySelector('[data-slot="tooltip-content"]')?.textContent ??
  null

// Longer than the delay before the tooltip opens.
async function pastTooltipDelay(interact: () => Promise<void>) {
  await act(async () => {
    await interact()
    await new Promise((resolve) => window.setTimeout(resolve, 400))
  })
}

it.each([
  { device: 'PC', isMobile: false, expected: 'Back to latest⌘↓' },
  { device: 'iPhone', isMobile: true, expected: null },
])(
  'shows the tooltip $expected under a pointer on the $device',
  async ({ isMobile, expected }) => {
    await render({ isMobile })
    await scrollUp(300)

    const target = find('.conversation-back-to-latest')

    await pastTooltipDelay(async () => {
      // A pointer left on the button by an earlier test never enters it again.
      await userEvent.unhover(target)
      await userEvent.hover(target)
    })

    expect(tooltip()).toEqual(expected)
  },
)

it('shows the tooltip when the keyboard focuses the button', async () => {
  await render()
  await scrollUp(300)
  const target = find('.conversation-back-to-latest')

  await pastTooltipDelay(async () => {
    // The pointer of an earlier test may rest where the button is.
    await userEvent.unhover(target)
    target.focus()
    await userEvent.tab({ shift: true })
    await userEvent.tab()
  })

  const actual = () => ({
    focused: document.activeElement === target,
    tooltip: tooltip(),
  })
  expect(actual()).toEqual({ focused: true, tooltip: 'Back to latest⌘↓' })
})

it('lies behind an open rewind menu', async () => {
  const own: ChatItem = {
    type: 'user',
    text: 'Sample message',
    rewindId: 'sample-rewind',
  }
  await render({
    actions: { ...actions, rewind: true },
    messages: [...replies, own, ...replies],
  })
  await scrollUp(300)
  // Puts the menu, which opens downward, over the button.
  act(() => {
    scroller().scrollTop +=
      find('.chat-rewind-menu summary').getBoundingClientRect().bottom -
      find('.conversation-back-to-latest').getBoundingClientRect().top
  })
  await nextFrames()
  await act(async () => userEvent.click(find('.chat-rewind-menu summary')))

  const target = find('.conversation-back-to-latest').getBoundingClientRect()
  const x = target.left + target.width / 2
  const y = target.top + target.height / 2
  const menu = find('.chat-rewind-menu-options').getBoundingClientRect()
  const actual = () => ({
    overlapping:
      x > menu.left && x < menu.right && y > menu.top && y < menu.bottom,
    menuInFront: Boolean(
      document.elementFromPoint(x, y)?.closest('.chat-rewind-menu-options'),
    ),
  })
  expect(actual()).toEqual({ overlapping: true, menuInFront: true })
})
