import '#index.css'

import { act } from 'react'
import { createRoot, type Root } from 'react-dom/client'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import { userEvent } from 'vitest/browser'

import { ConversationPaneView } from '#components/conversation-pane-view'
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

// Renders with a saved draft and images, while the keyboard is closed.
async function render(
  draft: string,
  {
    error = 'Sample error',
    images = 1,
    sending = false,
  }: { error?: string | null; images?: number; sending?: boolean } = {},
) {
  window.localStorage.setItem(
    `agent-watch-web:composer-draft:${session.id}`,
    draft,
  )
  root = createRoot(container)
  act(() => {
    root.render(
      <ConversationPaneView
        session={session}
        sessions={[session]}
        messages={Array.from({ length: 20 }, (_, index) => ({
          type: 'assistant' as const,
          text: `Sample message ${String(index)}`,
        }))}
        actions={{
          message: true,
          answerQuestion: true,
          permission: { approve: true, reject: true },
          interrupt: true,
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
        onAction={() => Promise.resolve(true)}
        onSelectSession={() => undefined}
      />,
    )
  })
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
  return {
    form: height('.conversation-composer'),
    text: height(message),
    buttons: Array.from(
      find('.conversation-composer').querySelectorAll('button[aria-label]'),
    )
      .filter((button) => button.checkVisibility())
      .map((button) => button.getAttribute('aria-label')),
    skills: container.querySelectorAll('[role="option"]').length,
    value: textarea().value,
    fromBottom: Math.round(
      scroll.scrollHeight - scroll.scrollTop - scroll.clientHeight,
    ),
  }
}

it('is one line without the keyboard and keeps the draft for the next opening', async () => {
  const draft = `${lines(5)} /sample`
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
    skills: 0,
    value: draft,
    fromBottom: 0,
  }
  expect(actual()).toEqual({
    resting: row,
    opened: {
      grown: true,
      buttons: ['Add attachment', 'Interrupt', 'Send message'],
      skills: 8,
      value: draft,
      fromBottom: 0,
    },
    closed: row,
    sameField: true,
    cut: true,
  })
})

it('shows the start of a scrolled draft in the one line', async () => {
  await render(lines(40), { images: 0, error: null })
  await openKeyboard()
  const openedScrolled = textarea().scrollTop > 0
  await closeKeyboard()

  const actual = () => ({ openedScrolled, closed: textarea().scrollTop })
  expect(actual()).toEqual({ openedScrolled: true, closed: 0 })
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
