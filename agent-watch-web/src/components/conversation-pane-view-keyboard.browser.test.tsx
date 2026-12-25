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
      <ConversationPaneView
        session={session}
        sessions={[session]}
        messages={messages}
        pendingDescendantCards={[sampleTodo(session, 1)]}
        actions={actions}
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
