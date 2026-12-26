import '#index.css'

import { act, type ComponentProps } from 'react'
import { createRoot, type Root } from 'react-dom/client'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import { userEvent } from 'vitest/browser'

import { ConversationPaneView } from '#components/conversation-pane-view'
import { InboxItemPaneView } from '#components/inbox-item-pane-view'
import { MarkdownSessionLinksProvider } from '#components/markdown-session-links'
import {
  sampleTodo,
  sessionWaitingForCritReview,
} from '#components/pending-cards-fixtures.test'
import type { ChatItem, Session, SessionActions } from '#types'
import type { WorkTypeStatus } from '#work-type-api'

let container: HTMLDivElement
let root: Root | null = null

// Drafts stay in memory past a test, keyed by the session, so each test has its
// own session.
let session: Session
let sessionCount = 0

const actions: SessionActions = {
  message: true,
  answerQuestion: true,
  permission: { approve: true, reject: true },
  interrupt: true,
  openInTerminal: true,
  rewind: false,
}

const workTypeStatus: Omit<WorkTypeStatus, 'session_id'> = {
  engine: 'claude',
  work_type: 'sample-role',
  pinned: true,
  persistent: true,
  current_skill_path: null,
  current_skill_version: null,
  version_in_context: null,
  context_skill_name: null,
  injected_at: null,
  delivery_next_part: null,
  delivery_parts: null,
  error: null,
  status: 'applied',
}

const messages: ChatItem[] = [
  ...Array.from({ length: 20 }, (_, index): ChatItem => ({
    type: 'assistant',
    text: `Sample message ${String(index)}`,
  })),
  { type: 'tool_in_progress', tool: 'Shell', target: 'echo sample' },
]

const question: ChatItem = {
  type: 'question',
  requestId: 'sample-question',
  questions: [
    {
      question: 'Which sample result should be kept?',
      choices: [{ label: 'First result' }, { label: 'Second result' }],
      multi_select: false,
      answer: null,
    },
  ],
}

const todo: ChatItem = {
  type: 'todo',
  seq: 8,
  title: 'Sample task',
  detail: null,
  completed: false,
  resolution: null,
  comment: null,
}

const proposal: ChatItem = {
  type: 'proposal',
  seq: 7,
  title: 'Sample proposal',
  summary: 'Select one sample option.',
  options: [
    {
      label: 'First option',
      description: null,
      pros: [],
      cons: [],
      recommended: false,
    },
  ],
  answer: null,
  resolved: false,
  resolution: null,
  comment: null,
}

beforeEach(() => {
  sessionCount += 1
  session = sessionWaitingForCritReview(
    `fixture-session-${String(sessionCount)}`,
    {
      category: 'in_progress',
      engine: 'claude',
      ancestorSessionIds: [],
      isWaitingForCritReview: false,
      restartWhenIdle: true,
      pullRequest: {
        number: 42,
        state: 'Open',
        owner: 'example-org',
        repo: 'example-service',
        title: 'Update the sample service',
        headSha: 'fixture-head',
        ciState: 'Successful',
        isCurrentBranch: true,
      },
    },
  )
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
  act(() => root?.unmount())
  root = null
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

async function render(
  overrides: Partial<ComponentProps<typeof ConversationPaneView>> = {},
) {
  root ??= createRoot(container)
  act(() => {
    root?.render(
      // Tells what the messages hold, such as a command, that this is a phone.
      <MarkdownSessionLinksProvider sessions={[]} isMobile>
        <ConversationPaneView
          session={session}
          sessions={[session]}
          messages={messages}
          pendingDescendantCards={[sampleTodo(session, 1)]}
          actions={actions}
          // A background task keeps the status band next to the waiting line.
          backgroundTasks={[
            {
              id: 'sample-task',
              kind: 'background_task',
              description: 'Watch the sample build',
              elapsedSeconds: 5,
            },
          ]}
          isMobile
          loading={false}
          error="Sample error"
          workTypeStatus={{ ...workTypeStatus, session_id: session.id }}
          mobileUpdateNotice={
            <div className="update-notice">
              <input aria-label="Header field" />
            </div>
          }
          sessionTabs={[
            { id: 'conversation', label: 'Conversation' },
            { id: 'sample', label: 'Sample' },
          ]}
          sessionTabPanels={[
            { id: 'sample', content: <input aria-label="Tab field" /> },
          ]}
          onAction={() => Promise.resolve(true)}
          onSelectSession={() => undefined}
          {...overrides}
        />
      </MarkdownSessionLinksProvider>,
    )
  })
  await nextFrames()
}

function find(selector: string): HTMLElement {
  const element = container.querySelector<HTMLElement>(selector)
  if (element === null) throw new Error(`Missing element: ${selector}`)
  return element
}

async function click(selector: string) {
  await act(async () => {
    await userEvent.click(find(selector))
  })
  await nextFrames()
}

async function focus(selector: string) {
  act(() => {
    find(selector).focus()
  })
  await nextFrames()
}

async function blur() {
  act(() => {
    if (document.activeElement instanceof HTMLElement) {
      document.activeElement.blur()
    }
  })
  await nextFrames()
}

const parts = {
  header: '.conversation-header',
  notice: '.update-notice',
  tabs: '.session-view-tabs',
  conversation: '.conversation-scroll',
  mergeBand: '.merge-band',
  restartBand: '.conversation-restart-pending',
  line: '.pending-cards-line',
  back: '.pending-cards-back',
  item: '.pending-card-item',
  status: '.conversation-status-band',
  composer: '.conversation-composer',
  error: '.conversation-error',
  usage: '.session-usage-row',
}

function shown() {
  return Object.entries(parts).flatMap(([name, selector]) =>
    container.querySelector(selector)?.checkVisibility({
      visibilityProperty: true,
    }) === true
      ? [name]
      : [],
  )
}

const everything = [
  'header',
  'notice',
  'tabs',
  'conversation',
  'mergeBand',
  'restartBand',
  'line',
  'status',
  'composer',
  'error',
  'usage',
]
const withItem = [
  ...everything.slice(0, 7),
  'back',
  'item',
  ...everything.slice(7),
]
const replying = ['conversation', 'composer', 'error']
const message = 'textarea[aria-label="Message"]'
const comment = '.chat-todo-comment'
const answer = '.chat-question-composer textarea'

async function openItem() {
  await click('.pending-cards-line')
  // Two items list their titles first.
  if (container.querySelector('.pending-card-row-trigger') !== null) {
    await click('.pending-card-row-trigger')
  }
}

it('keeps the conversation and the reply while it is typed, then shows the rest as it was', async () => {
  const two = [sampleTodo(session, 1), sampleTodo(session, 2)]
  // Pressing a row of the list takes the height of the whole screen.
  container.style.height = '844px'
  await render({ pendingDescendantCards: two })
  await openItem()
  const before = shown()
  await focus(message)
  const typing = shown()
  await render({
    pendingDescendantCards: [...two, sampleTodo(session, 3)],
  })
  const arrived = shown()
  await blur()
  const states = () => ({ before, typing, arrived, after: shown() })

  expect(states()).toEqual({
    before: withItem,
    typing: replying,
    arrived: replying,
    after: withItem,
  })
})

it('keeps the opened card without the reply while its comment is typed', async () => {
  await render()
  await openItem()
  const before = shown()
  await focus(comment)
  const typing = shown()
  await blur()
  const states = () => ({ before, typing, after: shown() })

  // The only item has no list to go back to.
  const opened = withItem.filter((part) => part !== 'back')
  expect(states()).toEqual({
    before: opened,
    typing: ['conversation', 'item', 'error'],
    after: opened,
  })
})

it('puts a question of the conversation and its buttons above the keyboard', async () => {
  await render({ messages: [...messages, question] })
  await focus(answer)

  const actual = () => {
    const bounds = find('.conversation-scroll').getBoundingClientRect()
    const inView = (selector: string) => {
      const box = find(selector).getBoundingClientRect()
      return box.top >= bounds.top && box.bottom <= bounds.bottom
    }
    return {
      shown: shown(),
      field: inView(answer),
      buttons: inView('.chat-question-actions'),
    }
  }
  expect(actual()).toEqual({
    shown: ['conversation', 'error'],
    field: true,
    buttons: true,
  })
})

async function typeInto(selector: string) {
  await click(selector)
  await act(async () => {
    await userEvent.keyboard('Sample reply')
  })
}

it.each([
  {
    name: 'Mark done of a to-do',
    card: todo,
    field: comment,
    button: '.chat-todo-footer .aw-button--primary',
  },
  {
    name: 'Reject of a to-do',
    card: todo,
    field: comment,
    button: '.chat-todo-reject',
  },
  {
    name: 'Ask for another option of a proposal',
    card: proposal,
    field: '.chat-proposal-comment',
    button: '.chat-proposal-actions .aw-button--outline',
  },
  {
    name: 'Send answers of a question',
    card: question,
    field: answer,
    button: '.chat-question-actions .aw-button--primary',
  },
  {
    name: 'No answer of a question',
    card: question,
    field: answer,
    button: '.chat-question-actions .aw-button--outline',
  },
  {
    name: 'a choice that answers at once',
    card: question,
    field: answer,
    button: '.chat-question-choice-row button',
  },
])(
  'sends the answer and closes the keyboard on $name',
  async ({ card, field, button }) => {
    const onAction = vi.fn(() => Promise.resolve(true))
    await render({
      messages: [...messages, card],
      pendingDescendantCards: [],
      onAction,
    })
    const before = shown()
    await typeInto(field)
    await click(button)

    const actual = () => ({
      calls: onAction.mock.calls.length,
      typing: document.activeElement?.matches('textarea'),
      shown: shown(),
    })
    expect(actual()).toEqual({ calls: 1, typing: false, shown: before })
  },
)

it.each([
  {
    name: 'a to-do',
    card: todo,
    field: comment,
    button: '.chat-todo-footer .aw-button--primary',
  },
  {
    name: 'a proposal',
    card: proposal,
    field: '.chat-proposal-comment',
    button: '.chat-proposal-actions .aw-button--outline',
  },
  {
    name: 'a question',
    card: question,
    field: answer,
    button: '.chat-question-actions .aw-button--primary',
  },
])(
  'keeps the text when sending the answer of $name fails',
  async ({ card, field, button }) => {
    const onAction = vi.fn(() => Promise.resolve(false))
    await render({
      messages: [...messages, card],
      pendingDescendantCards: [],
      onAction,
    })
    await typeInto(field)
    await click(button)

    const actual = () => ({
      calls: onAction.mock.calls.length,
      focused: document.activeElement === find(field),
      value: container.querySelector<HTMLTextAreaElement>(field)?.value,
    })
    expect(actual()).toEqual({
      calls: 1,
      focused: false,
      value: 'Sample reply',
    })
  },
)

it('keeps the warning of unsaved drafts while the reply is typed', async () => {
  vi.spyOn(Storage.prototype, 'setItem').mockImplementation(() => {
    throw new DOMException('Sample denial', 'SecurityError')
  })
  await render({ error: null })
  await typeInto(message)

  expect(shown()).toEqual(replying)
})

it('closes the keyboard on a press outside the card of the conversation', async () => {
  await render({ messages: [...messages, question] })
  await focus(answer)
  await act(async () => {
    await userEvent.click(find('.conversation-scroll'), {
      position: { x: 4, y: 4 },
    })
  })
  await nextFrames()

  const actual = () => ({
    focused: document.activeElement === find(answer),
    shown: shown(),
  })
  expect(actual()).toEqual({ focused: false, shown: everything })
})

it('keeps the field of a long item between its title and the keyboard', async () => {
  await render({
    pendingDescendantCards: [
      sampleTodo(session, 1, {
        detail: 'Check one line of the sample output.\n\n'.repeat(40),
      }),
    ],
  })
  await openItem()
  await focus(comment)

  const actual = () => {
    const field = find(comment).getBoundingClientRect()
    return {
      belowTitle:
        field.top >=
        find('.pending-card-item-top').getBoundingClientRect().bottom,
      aboveKeyboard: field.bottom <= container.getBoundingClientRect().bottom,
    }
  }
  expect(actual()).toEqual({ belowTitle: true, aboveKeyboard: true })
})

it('keeps the field in view when its card does not fit above the keyboard', async () => {
  const tall: ChatItem = {
    type: 'question',
    requestId: 'sample-questions',
    questions: Array.from({ length: 4 }, (_, index) => ({
      question: `Which sample result ${String(index)} should be kept?`,
      choices: [{ label: 'First result' }, { label: 'Second result' }],
      multi_select: false,
      answer: null,
    })),
  }
  await render({ messages: [...messages, tall] })
  await focus(answer)

  const actual = () => {
    const bounds = find('.conversation-scroll').getBoundingClientRect()
    const field = find(answer).getBoundingClientRect()
    return {
      below: field.top >= bounds.top,
      above: field.bottom <= bounds.bottom,
    }
  }
  expect(actual()).toEqual({ below: true, above: true })
})

it.each([
  { name: 'follows the latest message again', scrolls: false, atBottom: true },
  { name: 'stays where the user scrolled', scrolls: true, atBottom: false },
])('$name once a card above it is left', async ({ scrolls, atBottom }) => {
  await render({
    messages: [...messages, proposal, ...messages.slice(0, 6)],
    pendingDescendantCards: [],
  })
  const fromBottom = () => {
    const scroll = find('.conversation-scroll')
    return Math.round(
      scroll.scrollHeight - scroll.scrollTop - scroll.clientHeight,
    )
  }
  await focus('.chat-proposal-comment')
  const revealed = fromBottom() > 24
  if (scrolls) {
    act(() => {
      const scroll = find('.conversation-scroll')
      scroll.dispatchEvent(
        new WheelEvent('wheel', { bubbles: true, deltaY: -1 }),
      )
      scroll.scrollTop -= 100
    })
    await nextFrames()
  }
  await blur()
  const states = () => ({ revealed, atBottom: fromBottom() === 0 })

  expect(states()).toEqual({ revealed: true, atBottom })
})

it.each([
  { name: 'above the conversation', field: 'input[aria-label="Header field"]' },
  { name: 'of another tab', field: 'input[aria-label="Tab field"]' },
])('hides nothing for a field $name', async ({ field }) => {
  await render(
    field.includes('Tab')
      ? {
          activeSessionTabId: 'sample',
          visitedSessionTabIds: new Set(['conversation', 'sample']),
        }
      : {},
  )
  const before = shown()
  await focus(field)
  const states = () => ({
    focused: document.activeElement === find(field),
    shown: shown(),
  })

  expect(states()).toEqual({ focused: true, shown: before })
})

it.each([
  { succeeds: true, value: '' },
  { succeeds: false, value: 'Sample reply' },
])(
  'sends from the phone button and closes the keyboard (succeeds: $succeeds)',
  async ({ succeeds, value }) => {
    const onAction = vi.fn(() => Promise.resolve(succeeds))
    await render({ onAction })
    await click(message)
    await act(async () => {
      await userEvent.keyboard('Sample reply')
    })
    await click('[aria-label="Send message"]')

    const actual = () => ({
      calls: onAction.mock.calls,
      focused: document.activeElement === find(message),
      value: container.querySelector<HTMLTextAreaElement>(message)?.value,
    })
    expect(actual()).toEqual({
      calls: [['messages', { content: 'Sample reply' }]],
      focused: false,
      value,
    })
  },
)

async function attachFile() {
  const clipboard = new DataTransfer()
  clipboard.items.add(
    new File(['sample attachment'], 'sample-notes.txt', { type: 'text/plain' }),
  )
  act(() => {
    find(message).dispatchEvent(
      new ClipboardEvent('paste', {
        clipboardData: clipboard,
        bubbles: true,
        cancelable: true,
      }),
    )
  })
  await act(async () => {
    await vi.waitFor(() => find('[aria-label="Remove sample-notes.txt"]'))
  })
}

it.each([
  {
    name: 'interrupt',
    typed: 'Sample',
    attached: false,
    target: '.mobile-interrupt-button',
    value: 'Sample',
  },
  {
    name: 'a skill candidate',
    typed: '/sam',
    attached: false,
    target: '.composer-skill-suggestions [role="option"]',
    value: '/sample ',
  },
  {
    name: 'adding an attachment',
    typed: 'Sample',
    attached: false,
    target: '.conversation-composer [aria-label="Add attachment"]',
    value: 'Sample',
  },
  {
    name: 'removing an attachment',
    typed: 'Sample',
    attached: true,
    target: '[aria-label="Remove sample-notes.txt"]',
    value: 'Sample',
  },
])(
  'keeps the keyboard up on $name',
  async ({ typed, attached, target, value }) => {
    await render({
      skills: [{ name: 'sample', description: 'A sample skill' }],
    })
    await click(message)
    await act(async () => {
      await userEvent.keyboard(typed)
    })
    if (attached) await attachFile()
    await click(target)

    const actual = () => ({
      focused: document.activeElement === find(message),
      value: container.querySelector<HTMLTextAreaElement>(message)?.value,
    })
    expect(actual()).toEqual({ focused: true, value })
  },
)

type Point = { x: number; y: number }

function touch(
  target: Element,
  type: 'touchstart' | 'touchmove' | 'touchend',
  points: readonly Point[],
) {
  const touches = points.map(
    ({ x, y }, identifier) =>
      new Touch({ identifier, target, clientX: x, clientY: y }),
  )
  let prevented = false
  act(() => {
    prevented = !target.dispatchEvent(
      new TouchEvent(type, {
        bubbles: true,
        cancelable: true,
        touches,
        changedTouches: touches,
      }),
    )
  })
  return prevented
}

// Whether the end of the swipe was prevented, which keeps a browser from making
// a click of it.
function swipe(target: Element, from: Point, ...moves: Point[]) {
  touch(target, 'touchstart', [from])
  for (const move of moves) touch(target, 'touchmove', [move])
  return touch(target, 'touchend', [])
}

function focusedOn(selector: string) {
  return document.activeElement === find(selector)
}

const lastMessage = () =>
  Array.from(container.querySelectorAll('.message-actions p')).at(-1) ??
  find('.conversation-scroll')
const composerTop = () =>
  find('.conversation-composer').getBoundingClientRect().top
const paneBottom = () =>
  find('.conversation-pane').getBoundingClientRect().bottom

it.each([
  { name: 'short of the reply box', dx: 0, past: -2, focused: true },
  { name: 'at the reply box', dx: 0, past: 1, focused: false },
  {
    name: 'at the reply box, mostly sideways',
    dx: 300,
    past: 1,
    focused: true,
  },
])(
  'closes the keyboard by a swipe down the conversation that ends $name',
  async ({ dx, past, focused }) => {
    await render()
    await focus(message)
    const y = composerTop()
    swipe(lastMessage(), { x: 20, y: y - 100 }, { x: 20 + dx, y: y + past })

    expect(focusedOn(message)).toEqual(focused)
  },
)

it.each([
  { name: 'the field itself', from: comment },
  { name: 'the rest of its item', from: '.pending-card-item-top' },
])(
  'closes the keyboard of a comment by a swipe from $name',
  async ({ from }) => {
    await render()
    await openItem()
    await focus(comment)
    // The reply box is hidden, so the keyboard starts at the pane's bottom.
    const y = paneBottom()
    const states: boolean[] = []
    touch(find(from), 'touchstart', [{ x: 20, y: y - 100 }])
    touch(find(from), 'touchmove', [
      { x: 20, y: from === comment ? y - 91 : y - 1 },
    ])
    states.push(focusedOn(comment))
    touch(find(from), 'touchmove', [
      { x: 20, y: from === comment ? y - 90 : y },
    ])
    states.push(focusedOn(comment))

    expect(states).toEqual([true, false])
  },
)

it('scrolls the text of the reply to its top before a swipe counts', async () => {
  await render()
  await focus(message)
  await act(async () => {
    await userEvent.fill(find(message), 'Sample line\n'.repeat(40))
  })
  const field = find(message)
  field.scrollTop = 100
  const states: boolean[] = [field.scrollTop > 0]
  const move = (y: number) => {
    touch(field, 'touchmove', [{ x: 20, y }])
    states.push(focusedOn(message))
  }
  touch(field, 'touchstart', [{ x: 20, y: 100 }])
  move(150)
  field.scrollTop = 0
  move(159)
  move(160)

  expect(states).toEqual([true, true, true, false])
})

function selectInReply(start: number, end: number) {
  const field = find(message)
  if (field instanceof HTMLTextAreaElement) field.setSelectionRange(start, end)
}

const keptSwipes: { name: string; gesture: () => void | Promise<void> }[] = [
  {
    name: 'starts after a long press',
    gesture: async () => {
      touch(find(message), 'touchstart', [{ x: 20, y: 100 }])
      await new Promise((resolve) => setTimeout(resolve, 450))
      touch(find(message), 'touchmove', [{ x: 20, y: 130 }])
    },
  },
  {
    name: 'moves the cursor',
    gesture: () => {
      touch(find(message), 'touchstart', [{ x: 20, y: 100 }])
      selectInReply(0, 0)
      touch(find(message), 'touchmove', [{ x: 20, y: 130 }])
    },
  },
  {
    name: 'is made while text is selected',
    gesture: () => {
      selectInReply(0, 3)
      swipe(find(message), { x: 20, y: 100 }, { x: 20, y: 130 })
    },
  },
  {
    name: 'has two fingers',
    gesture: () => {
      const two = [
        { x: 20, y: 100 },
        { x: 60, y: 100 },
      ]
      touch(find(message), 'touchstart', two)
      touch(find(message), 'touchmove', [
        { x: 20, y: 130 },
        { x: 60, y: 130 },
      ])
    },
  },
  {
    name: 'starts on the skill candidates',
    gesture: async () => {
      await act(async () => {
        await userEvent.fill(find(message), '/sam')
      })
      swipe(
        find('.composer-skill-suggestions [role="option"]'),
        { x: 20, y: 100 },
        { x: 20, y: 130 },
      )
    },
  },
  {
    name: 'gains a second finger on the way',
    gesture: () => {
      const field = find(message)
      touch(field, 'touchstart', [{ x: 20, y: 100 }])
      touch(field, 'touchmove', [{ x: 20, y: 105 }])
      touch(field, 'touchstart', [
        { x: 20, y: 105 },
        { x: 60, y: 100 },
      ])
      touch(field, 'touchmove', [
        { x: 20, y: 130 },
        { x: 60, y: 130 },
      ])
    },
  },
]

it.each(keptSwipes)(
  'keeps the keyboard up on a swipe down that $name',
  async ({ gesture }) => {
    await render({
      skills: [{ name: 'sample', description: 'A sample skill' }],
    })
    await click(message)
    await act(async () => {
      await userEvent.keyboard('Sample')
    })
    await gesture()

    expect(focusedOn(message)).toEqual(true)
  },
)

it('closes the keyboard by a slow swipe that starts to move at once', async () => {
  await render()
  await focus(message)
  const y = composerTop()
  const target = lastMessage()
  touch(target, 'touchstart', [{ x: 20, y: y - 100 }])
  touch(target, 'touchmove', [{ x: 20, y: y - 90 }])
  await new Promise((resolve) => setTimeout(resolve, 450))
  touch(target, 'touchmove', [{ x: 20, y: y + 1 }])

  expect(focusedOn(message)).toEqual(false)
})

it('closes the keyboard only once in a swipe', async () => {
  await render()
  await focus(message)
  const field = find(message)
  const states: boolean[] = []
  touch(field, 'touchstart', [{ x: 20, y: 100 }])
  touch(field, 'touchmove', [{ x: 20, y: 130 }])
  states.push(focusedOn(message))
  await focus(message)
  touch(field, 'touchmove', [{ x: 20, y: 160 }])
  states.push(focusedOn(message))

  expect(states).toEqual([false, true])
})

it('makes no click of the swipe that closed the keyboard, only of the next tap', async () => {
  await render()
  await focus(message)
  const button = find('.conversation-composer [aria-label="Add attachment"]')
  const closing = swipe(button, { x: 20, y: 100 }, { x: 20, y: 110 })
  const next = swipe(button, { x: 20, y: 100 })

  const actual = () => ({ closing, next })
  expect(actual()).toEqual({ closing: true, next: false })
})

it('leaves a swipe down alone while nothing is typed', async () => {
  await render()
  const button = '.conversation-composer [aria-label="Add attachment"]'
  await focus(button)
  const y = composerTop()
  const prevented = swipe(
    lastMessage(),
    { x: 20, y: y - 100 },
    { x: 20, y: y + 1 },
  )

  const actual = () => ({ prevented, focused: focusedOn(button) })
  expect(actual()).toEqual({ prevented: false, focused: true })
})

// A synthetic press moves no focus, so `held` says whether a browser would have
// left it where it was.
async function tap(target: Element, pointerType = 'touch') {
  let held = false
  await act(async () => {
    target.dispatchEvent(
      new PointerEvent('pointerdown', { bubbles: true, pointerType }),
    )
    held = !target.dispatchEvent(
      new MouseEvent('mousedown', { bubbles: true, cancelable: true }),
    )
    for (const type of ['mouseup', 'click']) {
      target.dispatchEvent(
        new MouseEvent(type, { bubbles: true, cancelable: true }),
      )
    }
    await new Promise((resolve) => setTimeout(resolve, 0))
  })
  await nextFrames()
  return held
}

const menuOpen = () =>
  container.querySelector('.message-actions[data-menu-open]') !== null

it.each([
  {
    name: 'a tap on text while typing',
    typing: true,
    pointerType: 'touch',
    expected: { held: true, focused: false, menu: false },
  },
  {
    name: 'a tap on text while not typing',
    typing: false,
    pointerType: 'touch',
    expected: { held: false, focused: false, menu: true },
  },
  {
    name: 'a mouse press on text while typing',
    typing: true,
    pointerType: 'mouse',
    expected: { held: false, focused: true, menu: true },
  },
])('handles $name', async ({ typing, pointerType, expected }) => {
  await render()
  if (typing) await focus(message)
  const held = await tap(lastMessage(), pointerType)

  const actual = () => ({
    held,
    focused: focusedOn(message),
    menu: menuOpen(),
  })
  expect(actual()).toEqual(expected)
})

it.each([
  { name: 'closes the keyboard', movesFocus: false, focused: 'none' },
  { name: 'leaves the focus it moved', movesFocus: true, focused: 'other' },
])(
  'does what a tapped button does, then $name',
  async ({ movesFocus, focused }) => {
    const other = document.createElement('input')
    document.body.append(other)
    const onBackToLatest = vi.fn(() => {
      if (movesFocus) other.focus()
    })
    await render({ linkedWindow: true, onBackToLatest })
    // Back to latest shows only away from the bottom.
    act(() => {
      find('.conversation-scroll').scrollTop = 0
    })
    await nextFrames()
    await focus(message)
    const held = await tap(find('.conversation-back-to-latest'))

    const actual = () => ({
      held,
      calls: onBackToLatest.mock.calls.length,
      focused:
        document.activeElement === other
          ? 'other'
          : focusedOn(message)
            ? 'message'
            : 'none',
    })
    expect(actual()).toEqual({ held: true, calls: 1, focused })
    other.remove()
  },
)

const opensFromTap: {
  name: string
  added: ChatItem
  trigger: string
  opened: string
  close: () => void
}[] = [
  {
    name: 'an image',
    added: {
      type: 'user_with_content',
      content: [
        {
          type: 'image',
          source:
            'data:image/gif;base64,R0lGODlhAQABAIAAAAAAAP///yH5BAEAAAAALAAAAAABAAEAAAIBRAA7',
          available: true,
        },
      ],
    },
    trigger: '.image-lightbox-trigger',
    opened: '.image-lightbox-dialog',
    close: () => {
      document.querySelector<HTMLElement>('.image-lightbox-close')?.click()
    },
  },
  {
    name: 'the sheet of a command',
    // With `!`, which needs no list of the shell commands from the server.
    added: { type: 'assistant', text: 'Run `! echo sample` next.' },
    trigger: '.command-code',
    opened: '.mobile-sheet',
    close: () => {
      document.activeElement?.dispatchEvent(
        new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }),
      )
    },
  },
]

it.each(opensFromTap)(
  'gives the field no focus back once $name opened by a tap is closed',
  async ({ added, trigger, opened, close }) => {
    await render({ messages: [...messages, added] })
    await focus(message)
    await tap(find(trigger))
    const isOpen = () => document.querySelector(opened) !== null
    const before = isOpen()
    act(close)
    await nextFrames()

    const actual = () => ({
      before,
      after: isOpen(),
      focused: focusedOn(message),
    })
    expect(actual()).toEqual({ before: true, after: false, focused: false })
  },
)

it.each([
  {
    name: 'a question of the conversation',
    open: async () => {
      await render({ messages: [...messages, question] })
    },
    field: answer,
    target: '.chat-question-actions',
  },
  {
    name: 'a pending card',
    open: async () => {
      await render()
      await openItem()
    },
    field: comment,
    target: '.pending-card-item-top',
  },
])(
  'keeps the keyboard up on a tap inside the typed card, $name',
  async ({ open, field, target }) => {
    await open()
    await focus(field)
    await tap(find(target))

    expect(focusedOn(field)).toEqual(true)
  },
)

async function renderInboxItem() {
  root ??= createRoot(container)
  act(() => {
    root?.render(
      <InboxItemPaneView
        item={{
          key: 'sample-item',
          session,
          waiting: {
            kind: 'Merge',
            since: '2020-01-01T00:00:00.000Z',
            title: 'Sample item',
          },
        }}
        onBack={() => undefined}
        position={null}
        onOpenConversation={() => undefined}
        onOpenReview={() => undefined}
        content={{
          card: { message: todo },
          latestReply: null,
        }}
        cardProps={{
          actions,
          actionsReady: true,
          openInTerminalStatus: null,
          onAction: () => Promise.resolve(true),
          onOpenInTerminal: () => undefined,
          onSelectSession: () => undefined,
        }}
        footer={
          <form className="conversation-composer">
            <textarea aria-label="Message" />
          </form>
        }
      />,
    )
  })
  await nextFrames()
}

it.each([
  { name: 'the reply', field: message, edge: composerTop },
  { name: 'a comment', field: comment, edge: paneBottom },
])(
  'closes the keyboard of $name on an Inbox item by a swipe',
  async ({ field, edge }) => {
    await renderInboxItem()
    await focus(field)
    const y = edge()
    swipe(
      find('.inbox-item-pane-meta'),
      { x: 20, y: y - 100 },
      { x: 20, y: y + 1 },
    )

    expect(focusedOn(field)).toEqual(false)
  },
)

it.each([
  { name: 'outside', target: '.inbox-item-pane-meta', focused: false },
  { name: 'inside', target: '.pending-card-body', focused: true },
])(
  'handles a tap $name the card being typed in on an Inbox item',
  async ({ target, focused }) => {
    await renderInboxItem()
    await focus(comment)
    await tap(find(target))

    expect(focusedOn(comment)).toEqual(focused)
  },
)
