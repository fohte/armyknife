import '#index.css'

import { act, type ComponentProps } from 'react'
import { createRoot, type Root } from 'react-dom/client'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import { userEvent } from 'vitest/browser'

import { ConversationPaneView } from '#components/conversation-pane-view'
import { sessionWaitingForCritReview } from '#components/pending-cards-fixtures.test'
import { UserWithContent } from '#components/user-with-content'
import type { ChatItem, SessionActions } from '#types'

let container: HTMLDivElement
let root: Root | null = null

beforeEach(() => {
  vi.stubGlobal('IS_REACT_ACT_ENVIRONMENT', true)
  vi.stubGlobal(
    'fetch',
    vi.fn(() => Promise.resolve(new Response('{}'))),
  )
  container = document.createElement('div')
  container.style.width = '600px'
  document.body.append(container)
})

afterEach(() => {
  unmount()
  container.remove()
  window.localStorage.clear()
  vi.unstubAllGlobals()
})

function unmount() {
  if (root !== null) act(() => root?.unmount())
  root = null
}

function requireElement<T extends Element>(element: T | null | undefined): T {
  if (element === null || element === undefined) {
    throw new Error('Expected element was not rendered')
  }
  return element
}

function render(
  text: string,
  props: Partial<ComponentProps<typeof UserWithContent>> & { id?: string } = {},
) {
  const { id, ...rest } = props
  root ??= createRoot(container)
  act(() => {
    root?.render(
      <UserWithContent
        message={{ type: 'user', text, ...(id === undefined ? {} : { id }) }}
        {...rest}
      />,
    )
  })
}

function clip(scope: ParentNode = container) {
  return requireElement(
    scope.querySelector<HTMLElement>('.folded-user-text-clip'),
  )
}

function toggle(scope: ParentNode = container) {
  return requireElement(
    scope.querySelector<HTMLButtonElement>('.folded-user-text-toggle'),
  )
}

function click(element: HTMLElement) {
  act(() => {
    element.click()
  })
}

// The texts that the bottom edge of the folded message goes through.
function cutTexts() {
  const bottom = clip().getBoundingClientRect().bottom
  const texts = document.createTreeWalker(clip(), NodeFilter.SHOW_TEXT)
  const range = document.createRange()
  const found: string[] = []
  while (texts.nextNode() !== null) {
    range.selectNodeContents(texts.currentNode)
    for (const rect of range.getClientRects()) {
      if (rect.top < bottom - 0.5 && rect.bottom > bottom + 0.5) {
        found.push(texts.currentNode.textContent ?? '')
      }
    }
  }
  return found
}

function shownLines() {
  const lineHeight = Number.parseFloat(getComputedStyle(clip()).lineHeight)
  return clip().getBoundingClientRect().height / lineHeight
}

function view(scope: ParentNode = container) {
  const button = toggle(scope)
  return {
    button: button.hidden === false ? button.textContent : null,
    expanded: button.getAttribute('aria-expanded'),
    folded: clip(scope).style.maxHeight !== '',
  }
}

function viewWith<T>(rest: T) {
  return { ...view(), ...rest }
}

const folded = (lines: number) => ({
  button: `▸Show all ${String(lines)} lines`,
  expanded: 'false',
  folded: true,
})

const opened = { button: '▾Show less', expanded: 'true', folded: false }

const whole = { button: null, expanded: 'false', folded: false }

const numbered = (count: number) =>
  Array.from({ length: count }, (_, index) => `line ${String(index + 1)}`).join(
    '\n',
  )

it.each([
  { name: '12 lines', count: 12, expected: whole, shown: 12 },
  { name: '13 lines', count: 13, expected: folded(13), shown: 10 },
])('folds past 12 lines: $name', ({ count, expected, shown }) => {
  render(numbered(count))

  expect(
    viewWith({ shown: Math.round(shownLines()), cut: cutTexts() }),
  ).toEqual({ ...expected, shown, cut: [] })
})

it.each([
  { name: 'PC', isMobile: false, fontSize: '14px', width: '600px', height: 32 },
  {
    name: 'phone',
    isMobile: true,
    fontSize: '15px',
    width: '360px',
    height: 44,
  },
])(
  'counts blank lines of the design example on $name',
  ({ isMobile, fontSize, width, height }) => {
    container.style.fontSize = fontSize
    container.style.width = width
    render(
      [
        '通知の再送を直してほしい。',
        '',
        '今の動き',
        '- 失敗すると 5 秒待って送り直す',
        '- 何回でも続く',
        '',
        '直したあとの動き',
        '- 待ち時間は倍にしていく',
        '- 上限の回数で止める',
        '- 4xx は送り直さない',
        '- 止まった理由を出す',
        '',
        '終わったら変えたファイルを教えて。',
      ].join('\n'),
      { isMobile },
    )

    expect(
      viewWith({
        height: toggle().getBoundingClientRect().height,
        cut: cutTexts(),
        withinTenLines: shownLines() <= 10,
      }),
    ).toEqual({ ...folded(13), height, cut: [], withinTenLines: true })
  },
)

it('counts wrapped lines again when the width changes', async () => {
  container.style.width = '300px'
  render('A sample sentence that wraps. '.repeat(20))
  const lineHeight = Number.parseFloat(getComputedStyle(clip()).lineHeight)
  const content = requireElement(clip().firstElementChild)
  const lines = Math.round(content.getBoundingClientRect().height / lineHeight)
  const narrow = viewWith({ shown: Math.round(shownLines()) })

  container.style.width = '4000px'
  await expect.poll(() => view()).toEqual(whole)

  expect(narrow).toEqual({ ...folded(lines), shown: 10 })
})

// A code block has its own line height, so its count of lines is not asserted.
function cutState() {
  return {
    folded: view().folded,
    cut: cutTexts(),
    withinTenLines: shownLines() <= 10,
  }
}

it('cuts a long code block between its lines', () => {
  render(`\`\`\`\n${numbered(30)}\n\`\`\``)

  expect(cutState()).toEqual({ folded: true, cut: [], withinTenLines: true })
})

it('does not fold a message for a details block the user opened', async () => {
  render(
    `intro\n\n<details>\n<summary>More</summary>\n\n${numbered(30)}\n\n</details>`,
  )

  click(
    requireElement(
      container.querySelector<HTMLElement>('.markdown-details-summary'),
    ),
  )
  // Lets the resize observer see the new height.
  await act(
    () =>
      new Promise((resolve) => {
        requestAnimationFrame(() => setTimeout(resolve, 0))
      }),
  )

  expect(view()).toEqual(whole)
})

it('folds a message for a details block that is written open', () => {
  render(
    `intro\n\n<details open>\n<summary>More</summary>\n\n${numbered(30)}\n\n</details>`,
  )

  expect(view().folded).toEqual(true)
})

it('keeps a queued message open once it is delivered', () => {
  const queuedPromptId = 'fixture-queued'
  render('', {
    message: {
      type: 'queued_user',
      queuedPromptId,
      content: [{ type: 'text', text: numbered(30) }],
    },
  })
  click(toggle())
  unmount()

  render('', {
    message: {
      type: 'user',
      id: 'fixture-delivered',
      queuedPromptId,
      text: numbered(30),
    },
  })

  expect(view()).toEqual(opened)
})

it('stays folded when a link across the fold is clicked', async () => {
  // The link would open another page.
  container.addEventListener('click', (event) => {
    event.preventDefault()
  })
  render(
    `${numbered(9)}\n[${'sample link '.repeat(30)}](https://example.com)\n${numbered(10)}`,
  )
  const link = requireElement(clip().querySelector('a'))

  await act(() => userEvent.click(link, { position: { x: 5, y: 5 } }))

  expect(pressState(link)).toEqual({ folded: true, focused: true })
})

function pressState(pressed: Element) {
  return { folded: view().folded, focused: document.activeElement === pressed }
}

it('folds only the long text of a message with an image between texts', () => {
  render('', {
    message: {
      type: 'user_with_content',
      content: [
        { type: 'text', text: numbered(3) },
        {
          type: 'image',
          source: 'data:image/gif;base64,R0lGODlhAQABAAD/ACwAAAAAAQABAAACADs=',
          available: true,
        },
        { type: 'text', text: numbered(20) },
      ],
    },
  })

  const frames = Array.from(
    container.querySelectorAll('.folded-user-text'),
    (frame) => view(frame),
  )

  expect(frames).toEqual([whole, folded(20)])
})

it('leaves a message from another session whole', () => {
  render('', {
    message: {
      type: 'user_with_content',
      from: 'Example session',
      content: [{ type: 'text', text: numbered(30) }],
    },
  })

  expect(container.querySelector('.folded-user-text')).toEqual(null)
})

it.each([
  { name: 'a message with an id', id: 'fixture-kept', expected: opened },
  { name: 'a message without an id', id: undefined, expected: folded(30) },
])('after it is shown again, restores $name', ({ id, expected }) => {
  const props = id === undefined ? {} : { id }
  render(numbered(30), props)
  click(toggle())
  unmount()

  render(numbered(30), props)

  expect(view()).toEqual(expected)
})

it.each([
  { name: 'hidden above', scrollTop: 400, expectedOffset: 0 },
  { name: 'in view', scrollTop: 0, expectedOffset: 40 },
])(
  'folds with the start of the message $name',
  ({ scrollTop, expectedOffset }) => {
    container.className = 'conversation-scroll'
    container.style.cssText =
      'display: block; width: 600px; height: 200px; overflow: auto; padding: 40px 0 0'
    render(numbered(60))
    click(toggle())
    container.scrollTop = scrollTop

    click(toggle())

    const group = requireElement(container.querySelector('.chat-user-group'))
    const offset = Math.round(
      group.getBoundingClientRect().top - container.getBoundingClientRect().top,
    )
    expect(viewWith({ offset })).toEqual({
      ...folded(60),
      offset: expectedOffset,
    })
  },
)

const session = sessionWaitingForCritReview('fixture-session', {
  ancestorSessionIds: [],
  isWaitingForCritReview: false,
})

const actions: SessionActions = {
  message: true,
  answerQuestion: true,
  permission: { approve: true, reject: true },
  interrupt: true,
  openInTerminal: true,
  rewind: false,
}

function renderPane(messages: ChatItem[], start: number) {
  root ??= createRoot(container)
  container.style.cssText =
    'display: flex; flex-direction: column; width: 600px; height: 500px'
  act(() => {
    root?.render(
      <ConversationPaneView
        session={session}
        messages={messages}
        start={start}
        actions={actions}
        loading={false}
        error={null}
        onAction={() => Promise.resolve(true)}
        onSelectSession={() => undefined}
      />,
    )
  })
  return requireElement(
    container.querySelector<HTMLDivElement>('.conversation-scroll'),
  )
}

const replies: ChatItem[] = Array.from({ length: 20 }, (_, index) => ({
  type: 'assistant',
  text: `Sample reply ${String(index + 1)}.`,
}))

it('keeps the read position when an older page has a long message', () => {
  const scroll = renderPane(replies, 1)
  // Safari before 27 has no scroll anchoring, which would put back the position
  // that a fold made too late moved.
  scroll.style.overflowAnchor = 'none'
  act(() => {
    scroll.scrollTop = 30
    scroll.dispatchEvent(new Event('scroll'))
  })
  const retained = requireElement(
    container.querySelector('.chat-assistant-message'),
  )
  click(
    requireElement(
      container.querySelector<HTMLElement>('.conversation-load-older'),
    ),
  )
  const before = retained.getBoundingClientRect().top

  renderPane([{ type: 'user', text: numbered(60) }, ...replies], 0)

  const moved = Math.round(retained.getBoundingClientRect().top - before)
  expect(viewWith({ moved })).toEqual({ ...folded(60), moved: 0 })
})

const longLatest: ChatItem[] = [
  ...replies,
  {
    type: 'user',
    text: `${numbered(20)}\n[sample link](https://example.com)\n${numbered(40)}`,
  },
]

// Lets the conversation see a changed height.
const settle = () =>
  act(
    () =>
      new Promise<void>((resolve) => {
        requestAnimationFrame(() => setTimeout(resolve, 50))
      }),
  )

it('opens the latest message in place', async () => {
  const scroll = renderPane(longLatest, 0)
  await settle()
  const before = scroll.scrollTop

  click(toggle())
  await settle()

  expect(viewWith({ moved: scroll.scrollTop - before })).toEqual({
    ...opened,
    moved: 0,
  })
})

it('opens a message in place when only its button is in view', async () => {
  const scroll = renderPane([...longLatest, ...replies], 0)
  await settle()
  act(() => {
    // Inside the button, so that no part of the message stays in view for the
    // browser to anchor on.
    scroll.scrollTop +=
      toggle().getBoundingClientRect().top -
      scroll.getBoundingClientRect().top +
      4
    scroll.dispatchEvent(new Event('scroll'))
  })
  await settle()
  const before = scroll.scrollTop

  click(toggle())
  await settle()

  expect(viewWith({ moved: scroll.scrollTop - before })).toEqual({
    ...opened,
    moved: 0,
  })
})

it('opens the message when focus moves to a hidden link', async () => {
  const scroll = renderPane(longLatest, 0)
  await settle()
  const link = requireElement(clip().querySelector('a'))

  // After a key press, a focus is one that the keyboard moved.
  await act(() => userEvent.tab())
  act(() => {
    link.focus()
  })
  await settle()

  const bounds = scroll.getBoundingClientRect()
  const linkBounds = link.getBoundingClientRect()
  const linkInView =
    linkBounds.top >= bounds.top && linkBounds.bottom <= bounds.bottom
  expect(viewWith({ linkInView })).toEqual({ ...opened, linkInView: true })
})
