import '#index.css'

import { act } from 'react'
import { createRoot, type Root } from 'react-dom/client'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import { userEvent } from 'vitest/browser'

import { ConversationPaneView } from '#components/conversation-pane-view'
import type { ConversationPaneViewProps } from '#components/conversation-pane-view-props'
import type { Session } from '#types'

let container: HTMLDivElement
let root: Root

// Drafts and attachments stay in memory past a test, keyed by the session, so
// each test has its own session.
let session: Session
let sessionCount = 0

beforeEach(() => {
  sessionCount += 1
  session = {
    id: `reply-height-session-${String(sessionCount)}`,
    engine: 'claude',
    category: 'in_progress',
    isPaused: false,
    title: 'Sample session',
    preview: 'Sample preview',
    elapsedSeconds: 18,
    unread: false,
    kind: null,
    task: null,
    repo: 'sample/repo',
    project: 'sample',
    parent: null,
    ancestorSessionIds: [],
    pullRequest: null,
  }
  vi.stubGlobal('IS_REACT_ACT_ENVIRONMENT', true)
  vi.stubGlobal(
    'fetch',
    vi.fn(() => Promise.resolve(new Response('{}'))),
  )
  // The height left above the keyboard.
  container = document.createElement('div')
  container.style.cssText =
    'display:flex;flex-direction:column;width:390px;height:508px'
  document.body.append(container)
})

afterEach(() => {
  act(() => {
    root.unmount()
  })
  container.remove()
  vi.restoreAllMocks()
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

function find(selector: string): HTMLElement {
  const element = container.querySelector<HTMLElement>(selector)
  if (element === null) throw new Error(`Missing element: ${selector}`)
  return element
}

const message = 'textarea[aria-label="Message"]'

function textarea() {
  const element = find(message)
  if (!(element instanceof HTMLTextAreaElement)) {
    throw new Error('Missing the message field')
  }
  return element
}

function lines(count: number) {
  return Array.from(
    { length: count },
    (_, index) => `Sample line ${String(index + 1)}`,
  ).join('\n')
}

const sampleMessages = Array.from({ length: 20 }, (_, index) => ({
  type: 'assistant' as const,
  text: `Sample message ${String(index)}`,
}))

// Renders with a saved draft and images, while the keyboard is closed. Returns
// how to show other messages in the same pane.
async function render(
  draft: string,
  {
    error = 'Sample error',
    images = 1,
    sending = false,
    interrupt = true,
    onAction = () => Promise.resolve(true),
    messages = sampleMessages,
  }: {
    error?: string | null
    images?: number
    sending?: boolean
    interrupt?: boolean
    onAction?: ConversationPaneViewProps['onAction']
    messages?: ConversationPaneViewProps['messages']
  } = {},
) {
  window.localStorage.setItem(
    `agent-watch-web:composer-draft:${session.id}`,
    draft,
  )
  root = createRoot(container)
  const show = (shown: ConversationPaneViewProps['messages']) => {
    act(() => {
      root.render(
        <ConversationPaneView
          session={session}
          sessions={[session]}
          messages={shown}
          // Left out, each would be a new value on every render of the pane,
          // which reads the conversation again as if it had changed.
          newerMessages={[]}
          linkedWindowMessages={[]}
          onPruneOldMessages={() => undefined}
          actions={{
            message: true,
            answerQuestion: true,
            permission: { approve: true, reject: true },
            interrupt,
            openInTerminal: true,
            rewind: false,
          }}
          skills={Array.from({ length: 8 }, (_, index) => ({
            name: `sample-${String(index + 1)}`,
            description: 'A sample skill',
          }))}
          isMobile
          loading={false}
          error={error}
          sending={sending}
          onAction={onAction}
          onSelectSession={() => undefined}
        />,
      )
    })
  }
  show(messages)
  // Waits before pasting: a scroll event from opening the pane that arrives
  // after the image has grown the reply counts as a scroll away from the latest
  // message.
  await nextFrames()
  const clipboard = new DataTransfer()
  const gif = Uint8Array.from(
    window.atob('R0lGODlhAQABAAD/ACwAAAAAAQABAAACADs='),
    (character) => character.charCodeAt(0),
  )
  for (let index = 0; index < images; index += 1) {
    clipboard.items.add(
      new File([gif], `sample-${String(index)}.gif`, { type: 'image/gif' }),
    )
  }
  act(() => {
    textarea().dispatchEvent(
      new ClipboardEvent('paste', {
        clipboardData: clipboard,
        bubbles: true,
        cancelable: true,
      }),
    )
  })
  if (images > 0) {
    await act(async () => {
      await vi.waitFor(() =>
        find(`.composer-attachment:nth-child(${String(images)})`),
      )
    })
  }
  await nextFrames()
  return show
}

async function openKeyboard() {
  act(() => {
    textarea().focus()
    textarea().setSelectionRange(
      textarea().value.length,
      textarea().value.length,
    )
  })
  await nextFrames()
}

async function closeKeyboard() {
  act(() => {
    textarea().blur()
  })
  await nextFrames()
}

async function type(keys: string) {
  await act(async () => {
    await userEvent.keyboard(keys)
  })
  await nextFrames()
}

function height(selector: string) {
  return Math.round(find(selector).getBoundingClientRect().height)
}

function fits(selector: string) {
  const bounds = container.getBoundingClientRect()
  const box = find(selector).getBoundingClientRect()
  return box.top >= bounds.top && box.bottom <= bounds.bottom
}

function textScrolls() {
  return textarea().scrollHeight > textarea().clientHeight
}

function endShown() {
  const field = textarea()
  return field.scrollTop + field.clientHeight >= field.scrollHeight - 1
}

function sizes() {
  return {
    box: height('.composer-box'),
    text: height(message),
  }
}

it('grows to show an image and five lines', async () => {
  await render(lines(5))
  await openKeyboard()

  const actual = () => ({
    composerFits: fits('.conversation-composer'),
    errorFits: fits('.conversation-error'),
    attachments: height('.composer-attachments'),
    textScrolls: textScrolls(),
    conversationShown: height('.conversation-timeline-area') > 0,
  })
  expect(actual()).toEqual({
    composerFits: true,
    errorFits: true,
    attachments: 97,
    textScrolls: false,
    conversationShown: true,
  })
})

it('fits everything above the keyboard and scrolls a longer text inside', async () => {
  // Two rows of images reach the height limit of the attachments.
  await render(lines(40), { images: 8, sending: true })

  // The warning shows up once a draft fails to be saved.
  vi.spyOn(Storage.prototype, 'setItem').mockImplementation(() => {
    throw new DOMException('Sample denial', 'SecurityError')
  })
  await openKeyboard()
  await type('{Shift>}{Enter}{/Shift}Sample end')

  const actual = () => ({
    warningFits: fits('p.conversation-error[role="status"]'),
    statusFits: fits('.composer-status'),
    composerFits: fits('.conversation-composer'),
    errorFits: fits('p.conversation-error[role="alert"]'),
    attachments: height('.composer-attachments'),
    conversation: height('.conversation-timeline-area'),
    textScrolls: textScrolls(),
    endShown: endShown(),
    value: textarea().value,
  })
  expect(actual()).toEqual({
    value: `${lines(40)}\nSample end`,
    warningFits: true,
    statusFits: true,
    composerFits: true,
    errorFits: true,
    attachments: 144,
    conversation: 0,
    textScrolls: true,
    endShown: true,
  })
})

it('stays where it is while the start of a tall reply is edited', async () => {
  await render(lines(40))
  await openKeyboard()
  act(() => {
    textarea().setSelectionRange(0, 0)
    textarea().scrollTop = 0
  })
  await type('x')

  const actual = () => ({
    value: textarea().value,
    scrollTop: textarea().scrollTop,
  })
  expect(actual()).toEqual({ value: `x${lines(40)}`, scrollTop: 0 })
})

it('keeps the latest message in view while a tall reply is typed', async () => {
  await render(lines(5))
  await openKeyboard()
  const fromBottom = () => {
    const scroll = find('.conversation-scroll')
    return Math.round(
      scroll.scrollHeight - scroll.scrollTop - scroll.clientHeight,
    )
  }
  const before = fromBottom()
  await type(' more')
  const states = () => ({ before, after: fromBottom() })

  expect(states()).toEqual({ before: 0, after: 0 })
})

it('returns to its usual height without the keyboard and grows again with it', async () => {
  await render(lines(40))
  const resting = sizes()
  await openKeyboard()
  const opened = sizes()
  await closeKeyboard()
  const closed = sizes()
  await openKeyboard()
  const reopened = sizes()

  const states = () => ({
    restingBox: resting.box,
    grown: opened.text > resting.text,
    closed,
    reopened,
  })
  expect(states()).toEqual({
    restingBox: 240,
    grown: true,
    closed: resting,
    reopened: opened,
  })
})

function replyRow() {
  const scroll = find('.conversation-scroll')
  const buttons = Array.from(
    find('.conversation-composer').querySelectorAll(
      'button:not([role="option"])',
    ),
  ).filter((button) => button.checkVisibility())
  return {
    form: height('.conversation-composer'),
    text: height(message),
    buttons: buttons.map(
      (button) => button.getAttribute('aria-label') ?? button.textContent,
    ),
    icons: buttons.map((button) => {
      const icon = button.querySelector('svg')
      return icon === null
        ? null
        : Math.round(icon.getBoundingClientRect().width)
    }),
    skills: container.querySelectorAll('[role="option"]').length,
    value: textarea().value,
    fromBottom: Math.round(
      scroll.scrollHeight - scroll.scrollTop - scroll.clientHeight,
    ),
  }
}

it('is one line without the keyboard and keeps the draft for the next opening', async () => {
  const draft = `${lines(5)} /sample`
  session = { ...session, isTurnRunning: true }
  await render(draft, { images: 0, error: null })
  const field = textarea()
  const resting = replyRow()
  await openKeyboard()
  const opened = replyRow()
  await closeKeyboard()
  const closed = replyRow()
  const text = find('.composer-thin-text')

  const actual = () => ({
    resting,
    opened: {
      grown: opened.text > resting.text,
      buttons: opened.buttons,
      skills: opened.skills,
      value: opened.value,
      fromBottom: opened.fromBottom,
    },
    closed,
    sameField: textarea() === field,
    cut: text.scrollWidth > text.clientWidth,
  })
  // 6px above the 44px row, 30px under it and 1px of border.
  const row = {
    form: 81,
    text: 44,
    buttons: ['Add attachment', 'Interrupt'],
    icons: [22, 22],
    skills: 0,
    value: draft,
    fromBottom: 0,
  }
  expect(actual()).toEqual({
    resting: row,
    opened: {
      grown: true,
      buttons: ['Add attachment', 'Interrupt', 'When idle', 'Send message'],
      skills: 8,
      value: draft,
      fromBottom: 0,
    },
    closed: row,
    sameField: true,
    cut: true,
  })
})

it('brings the latest message to the bottom as the reply grows over spacing', async () => {
  await render(lines(5), { images: 0, error: null })
  const scroll = find('.conversation-scroll')
  const below = () => {
    const latest = Array.from(
      scroll.querySelectorAll('.chat-assistant-message'),
    ).at(-1)
    if (latest === undefined) throw new Error('Missing the latest message')
    return Math.round(
      scroll.getBoundingClientRect().bottom -
        latest.getBoundingClientRect().bottom,
    )
  }
  const resting = below()
  // What is left behind as a card at the end of the conversation shrinks.
  scroll.style.setProperty(
    '--conversation-anchor-extra-padding-bottom',
    '100px',
  )
  await openKeyboard()

  expect(below()).toEqual(resting)
})

it('keeps following after a wheel that moves nothing and a taller reply', async () => {
  const todo = {
    type: 'todo' as const,
    seq: 1,
    title: 'Sample todo',
    detail: lines(6).replaceAll('\n', '\n\n'),
    completed: false,
    resolution: null,
    comment: null,
  }
  // Tall enough to show a message above the card, which holds its place as the
  // card shrinks.
  container.style.height = '800px'
  const show = await render('Sample reply', {
    images: 0,
    error: null,
    messages: [...sampleMessages, todo],
  })
  const scroll = find('.conversation-scroll')
  const below = () => {
    const latest = scroll.lastElementChild
    if (latest === null) throw new Error('Missing the latest message')
    return Math.round(
      scroll.getBoundingClientRect().bottom -
        latest.getBoundingClientRect().bottom,
    )
  }
  const trace: string[] = []
  const state = (at: string) => {
    trace.push(
      [
        at,
        Math.round(scroll.scrollTop),
        scroll.scrollHeight,
        scroll.clientHeight,
        below(),
        scroll.style.getPropertyValue(
          '--conversation-anchor-extra-padding-bottom',
        ),
        height('.conversation-composer'),
      ].join(' '),
    )
  }
  scroll.addEventListener('scroll', () => {
    state('scroll')
  })
  state('mounted')
  // The card shrinks as it is completed, which leaves spacing under it.
  show([
    ...sampleMessages,
    { ...todo, completed: true, resolution: 'completed' as const },
  ])
  state('shown')
  await nextFrames()
  state('resolved')
  // Nothing is left to scroll, so no scroll event follows the wheel.
  act(() => {
    scroll.dispatchEvent(new WheelEvent('wheel', { deltaY: 100 }))
  })
  await openKeyboard()
  state('opened')
  await type(`{Shift>}${'{Enter}'.repeat(6)}{/Shift}`)
  state('typed')

  expect(trace).toEqual([])
})

it('shows the start of a scrolled draft in the one line', async () => {
  await render(lines(40), { images: 0, error: null })
  await openKeyboard()
  const openedScrolled = textarea().scrollTop > 0
  await closeKeyboard()

  const actual = () => ({ openedScrolled, closed: textarea().scrollTop })
  expect(actual()).toEqual({ openedScrolled: true, closed: 0 })
})

async function press(selector: string) {
  await act(async () => {
    await userEvent.click(find(selector))
  })
  await nextFrames()
}

it('sends from the one line while no turn runs', async () => {
  const onAction = vi.fn<ConversationPaneViewProps['onAction']>(() =>
    Promise.resolve(true),
  )
  await render('Sample reply', {
    images: 0,
    error: null,
    interrupt: false,
    onAction,
  })
  const { buttons, icons } = replyRow()
  await press('[aria-label="Send message"]')

  const actual = () => ({
    buttons,
    icons,
    calls: onAction.mock.calls,
    value: textarea().value,
  })
  expect(actual()).toEqual({
    buttons: ['Add attachment', 'Send message'],
    icons: [22, 22],
    calls: [['messages', { content: 'Sample reply' }]],
    value: '',
  })
})

it('goes back to one line as the image is removed', async () => {
  await render('Sample reply', { error: null })
  const tall = replyRow().form > 81
  await press('[aria-label="Remove sample-0.gif"]')

  const actual = () => ({ tall, removed: replyRow().form })
  expect(actual()).toEqual({ tall: true, removed: 81 })
})

it('stays one line when the keyboard closes after a quoting reply', async () => {
  await render('', { images: 0, error: null })
  const quoted = Array.from(
    container.querySelectorAll('.chat-assistant-message p'),
  ).at(-1)
  if (quoted === undefined) throw new Error('Missing a message to quote')
  act(() => {
    window.getSelection()?.selectAllChildren(quoted)
  })
  await act(async () => {
    await vi.waitFor(() => find('.conversation-selection-reply button'))
  })
  await press('.conversation-selection-reply button')
  const replying = document.activeElement === textarea()
  textarea().setSelectionRange(0, 0)
  await closeKeyboard()
  const closed = {
    typing: document.activeElement === textarea(),
    text: height(message),
  }
  act(() => {
    textarea().focus()
  })
  await nextFrames()

  const actual = () => ({
    replying,
    closed,
    caret: textarea().selectionStart,
    value: textarea().value,
  })
  expect(actual()).toEqual({
    replying: true,
    closed: { typing: false, text: 44 },
    caret: 0,
    value: '> Sample message 19\n\n',
  })
})

it('keeps the skill list above a short reply', async () => {
  await render('', { error: null })
  await openKeyboard()
  await type('/')

  const actual = () => {
    const list = find('.composer-skill-suggestions').getBoundingClientRect()
    const box = find('.composer-box').getBoundingClientRect()
    return {
      overlap: Math.round(list.bottom - box.top),
      height: Math.round(list.height),
    }
  }
  // 1px of border and the 10px the list reaches into the box.
  expect(actual()).toEqual({ overlap: 11, height: 280 })
})

it.each([
  { name: 'alone', error: null },
  { name: 'above an error', error: 'Sample error' },
  { name: 'above a long error', error: 'Sample error '.repeat(40) },
])(
  'offers every skill within the screen over a tall reply $name',
  async ({ error }) => {
    await render(`${lines(40)} `, { error })
    await openKeyboard()
    await type('/')

    const list = () => find('.composer-skill-suggestions')
    const shown = () => ({
      fits: fits('.composer-skill-suggestions'),
      threeOptions:
        list().clientHeight >=
        Array.from(list().querySelectorAll('[role="option"]'))
          .slice(0, 3)
          .reduce(
            (total, option) => total + option.getBoundingClientRect().height,
            0,
          ),
    })
    const before = shown()
    await act(async () => {
      await userEvent.click(find('li:last-child > [role="option"]'))
    })
    await nextFrames()

    const actual = () => ({
      before,
      value: textarea().value,
    })
    expect(actual()).toEqual({
      before: { fits: true, threeOptions: true },
      value: `${lines(40)} /sample-8 `,
    })
  },
)
