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
import type { ChatItem, SessionActions } from '#types'
import type { WorkTypeStatus } from '#work-type-api'

let container: HTMLDivElement
let root: Root | null = null

const session = sessionWaitingForCritReview('fixture-session', {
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
})

const actions: SessionActions = {
  message: true,
  answerQuestion: true,
  permission: { approve: true, reject: true },
  interrupt: true,
  openInTerminal: true,
  rewind: false,
}

const workTypeStatus: WorkTypeStatus = {
  session_id: session.id,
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

beforeEach(() => {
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
        workTypeStatus={workTypeStatus}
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

it('answers a question by a button without the field losing the focus first', async () => {
  const onAction = vi.fn(() => new Promise<boolean>(() => undefined))
  await render({ messages: [...messages, question], onAction })
  await focus(answer)
  await click('.chat-question-actions .aw-button--outline')

  const actual = () => onAction.mock.calls.length
  expect(actual()).toEqual(1)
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

it.each([
  {
    name: 'interrupt',
    typed: 'Sample',
    target: '.mobile-interrupt-button',
    value: 'Sample',
  },
  {
    name: 'a skill candidate',
    typed: '/sam',
    target: '.composer-skill-suggestions [role="option"]',
    value: '/sample ',
  },
])('keeps the keyboard up on $name', async ({ typed, target, value }) => {
  await render({
    skills: [{ name: 'sample', description: 'A sample skill' }],
  })
  await click(message)
  await act(async () => {
    await userEvent.keyboard(typed)
  })
  await click(target)

  const actual = () => ({
    focused: document.activeElement === find(message),
    value: container.querySelector<HTMLTextAreaElement>(message)?.value,
  })
  expect(actual()).toEqual({ focused: true, value })
})
