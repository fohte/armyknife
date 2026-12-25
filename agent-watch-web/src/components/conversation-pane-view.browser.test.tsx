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
import type { ChatItem, PendingCard, SessionActions } from '#types'

let container: HTMLDivElement
let root: Root | null = null

const parent = sessionWaitingForCritReview('fixture-parent', {
  ancestorSessionIds: [],
  isWaitingForCritReview: false,
})
const child = sessionWaitingForCritReview('fixture-child')
const actions: SessionActions = {
  message: true,
  answerQuestion: true,
  permission: { approve: true, reject: true },
  interrupt: true,
  openInTerminal: true,
  rewind: false,
}

const landmarks = [
  ['.conversation-header', 'header'],
  ['.conversation-restart-pending', 'restart banner'],
  ['.conversation-ended:not(.conversation-restart-pending)', 'ended banner'],
  ['.stuck-session-band', 'stuck band'],
  ['.pending-cards', 'pending cards'],
  ['.conversation-status-band', 'status band'],
  ['.conversation-composer', 'composer'],
] as const

beforeEach(() => {
  vi.stubGlobal('IS_REACT_ACT_ENVIRONMENT', true)
  vi.stubGlobal(
    'fetch',
    vi.fn(() => Promise.resolve(new Response('{}'))),
  )
  container = document.createElement('div')
  document.body.append(container)
})

afterEach(() => {
  if (root !== null) act(() => root?.unmount())
  root = null
  container.remove()
  window.localStorage.clear()
  vi.unstubAllGlobals()
})

function requireElement<T extends Element>(element: T | null | undefined): T {
  if (element === null || element === undefined) {
    throw new Error('Expected element was not rendered')
  }
  return element
}

it.each([
  {
    name: 'above the composer',
    restartWhenIdle: false,
    overrides: {},
    expected: ['header', 'pending cards', 'status band', 'composer'],
  },
  {
    name: 'below the restart banner while the session runs',
    restartWhenIdle: true,
    overrides: {},
    expected: [
      'header',
      'restart banner',
      'pending cards',
      'status band',
      'composer',
    ],
  },
  {
    name: 'below the restart banner while the session is starting',
    restartWhenIdle: true,
    overrides: { startup: 'pending' as const },
    expected: ['header', 'restart banner', 'pending cards'],
  },
  {
    name: 'nowhere when a pending restart meets an ended session',
    restartWhenIdle: true,
    overrides: { message: false },
    expected: ['header', 'restart banner'],
  },
  {
    name: 'nowhere while a session with a pending restart is stuck',
    restartWhenIdle: true,
    overrides: { startup: 'stuck' as const },
    expected: ['header', 'restart banner'],
  },
  {
    name: 'nowhere in an ended conversation',
    restartWhenIdle: false,
    overrides: { message: false },
    expected: ['header', 'ended banner'],
  },
  {
    name: 'nowhere while the session is stuck',
    restartWhenIdle: false,
    overrides: { startup: 'stuck' as const },
    expected: ['header', 'stuck band'],
  },
])(
  'puts the child review line $name',
  ({ restartWhenIdle, overrides, expected }) => {
    root = createRoot(container)
    act(() => {
      root?.render(
        <ConversationPaneView
          session={{ ...parent, restartWhenIdle }}
          sessions={[parent, child]}
          messages={[]}
          actions={{ ...actions, ...overrides }}
          loading={false}
          error={null}
          onAction={() => Promise.resolve(true)}
          onSelectSession={() => undefined}
        />,
      )
    })

    const rendered = Array.from(
      container.querySelectorAll(
        landmarks.map(([selector]) => selector).join(', '),
      ),
      (element) =>
        landmarks.find(([selector]) => element.matches(selector))?.[1],
    )
    expect(rendered).toEqual(expected)
  },
)

it('hides the phone composer while a card comment is typed and restores it when the keyboard closes', async () => {
  const pendingTodo: PendingCard = {
    sessionId: parent.id,
    sessionTitle: parent.title,
    own: true,
    item: {
      type: 'todo',
      seq: 9,
      title: 'Review the sample output',
      detail: null,
      folded: false,
      addedFolded: false,
      completed: false,
      resolution: null,
      createdAt: '2026-01-01T00:00:00Z',
      comment: null,
    },
  }
  root = createRoot(container)
  act(() => {
    root?.render(
      <ConversationPaneView
        session={parent}
        sessions={[parent]}
        messages={[]}
        pendingDescendantCards={[pendingTodo]}
        actions={actions}
        isMobile
        loading={false}
        error={null}
        onAction={() => Promise.resolve(true)}
        onSelectSession={() => undefined}
      />,
    )
  })

  await act(async () => {
    await userEvent.click(
      requireElement(container.querySelector('.pending-cards-line')),
    )
  })
  await act(async () => {
    await userEvent.click(
      requireElement(document.querySelector('.chat-todo-comment')),
    )
  })
  const hiddenWhileEditing =
    container.querySelector('.conversation-composer') === null
  act(() => {
    requireElement(
      document.querySelector<HTMLTextAreaElement>('.chat-todo-comment'),
    ).blur()
  })

  function getComposerState() {
    return {
      hiddenWhileEditing,
      restoredAfterClose:
        container.querySelector('.conversation-composer') !== null,
    }
  }

  expect(getComposerState()).toEqual({
    hiddenWhileEditing: true,
    restoredAfterClose: true,
  })
})

it('leaves Question shortcuts inactive only while a pending item is open', async () => {
  const onAction = vi.fn(() => Promise.resolve(true))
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
  const pendingTodo: PendingCard = {
    sessionId: parent.id,
    sessionTitle: parent.title,
    own: true,
    item: {
      type: 'todo',
      seq: 12,
      title: 'Review the sample result',
      detail: null,
      folded: false,
      addedFolded: false,
      completed: false,
      resolution: null,
      createdAt: '2026-01-01T00:00:00Z',
      comment: null,
    },
  }
  root = createRoot(container)
  act(() => {
    root?.render(
      <ConversationPaneView
        session={parent}
        sessions={[parent]}
        messages={[question]}
        pendingDescendantCards={[pendingTodo]}
        actions={actions}
        loading={false}
        error={null}
        onAction={onAction}
        onSelectSession={() => undefined}
      />,
    )
  })

  await act(async () => {
    await userEvent.click(
      requireElement(container.querySelector('.pending-cards-line')),
    )
  })
  await act(async () => {
    await userEvent.keyboard('1')
  })
  const callsWhileOpen = onAction.mock.calls.length
  await act(async () => {
    await userEvent.click(
      requireElement(container.querySelector('.pending-cards-line')),
    )
  })
  await act(async () => {
    await userEvent.keyboard('1')
  })

  function getKeyboardActionState() {
    return {
      callsWhileOpen,
      callsAfterClosing: onAction.mock.calls.length,
    }
  }

  expect(getKeyboardActionState()).toEqual({
    callsWhileOpen: 0,
    callsAfterClosing: 1,
  })
})

it.each([
  { state: 'ended', actions: { ...actions, message: false } },
  { state: 'stuck', actions: { ...actions, startup: 'stuck' as const } },
])(
  'keeps a pending to-do visible for a $state session',
  ({ actions: stateActions }) => {
    const pendingTodo: PendingCard = {
      sessionId: parent.id,
      sessionTitle: parent.title,
      own: true,
      item: {
        type: 'todo',
        seq: 2,
        title: 'Review the sample output',
        detail: null,
        folded: false,
        addedFolded: false,
        completed: false,
        resolution: null,
        createdAt: '2026-01-01T00:00:00Z',
        comment: null,
      },
    }
    root = createRoot(container)
    act(() => {
      root?.render(
        <ConversationPaneView
          session={parent}
          sessions={[parent, child]}
          messages={[]}
          pendingDescendantCards={[pendingTodo]}
          actions={stateActions}
          loading={false}
          error={null}
          onAction={() => Promise.resolve(true)}
          onSelectSession={() => undefined}
        />,
      )
    })

    function getRenderedPendingState() {
      return {
        line: container.querySelector('.pending-cards-line')?.textContent,
      }
    }
    expect(getRenderedPendingState()).toEqual({
      line: 'To-doReview the sample outputShow ▴',
    })
  },
)

const readingMessages: ChatItem[] = Array.from({ length: 30 }, (_, index) => ({
  type: 'assistant',
  text: `Sample message ${String(index)}`,
}))

function waitingTodo(seq: number) {
  return sampleTodo(parent, seq)
}

function readingState(scroll: HTMLDivElement, readingAt: number) {
  return {
    line: container.querySelector('.pending-cards-line') !== null,
    scrolledUp: readingAt < scroll.scrollHeight - scroll.clientHeight - 24,
    scrollTop: scroll.scrollTop,
  }
}

function renderConversation(
  overrides: Partial<ComponentProps<typeof ConversationPaneView>>,
) {
  root ??= createRoot(container)
  act(() => {
    root?.render(
      <ConversationPaneView
        session={parent}
        sessions={[parent]}
        messages={readingMessages}
        actions={actions}
        loading={false}
        error={null}
        onAction={() => Promise.resolve(true)}
        onSelectSession={() => undefined}
        {...overrides}
      />,
    )
  })
}

async function nextFrames() {
  await act(async () => {
    await new Promise((resolve) => {
      window.requestAnimationFrame(() => window.requestAnimationFrame(resolve))
    })
  })
}

async function renderScrollable() {
  container.style.cssText = 'display:flex;flex-direction:column;height:600px'
  renderConversation({})
  await nextFrames()
  return requireElement(
    container.querySelector<HTMLDivElement>('.conversation-scroll'),
  )
}

it('keeps the latest message in view while the line and the list come and go', async () => {
  const scroll = await renderScrollable()
  const states: { rows: number; belowView: number }[] = []
  const record = async () => {
    await nextFrames()
    states.push({
      rows: container.querySelectorAll('.pending-card-row').length,
      belowView: Math.round(
        scroll.scrollHeight - scroll.scrollTop - scroll.clientHeight,
      ),
    })
  }
  const pressLine = () =>
    act(async () => {
      await userEvent.click(
        requireElement(container.querySelector('.pending-cards-line')),
      )
    })
  renderConversation({
    pendingDescendantCards: [1, 2, 3].map(waitingTodo),
  })
  await record()
  await pressLine()
  await record()
  await pressLine()
  await record()
  renderConversation({ pendingDescendantCards: [] })
  await record()

  expect(states).toEqual([
    { rows: 0, belowView: 0 },
    { rows: 3, belowView: 0 },
    { rows: 0, belowView: 0 },
    { rows: 0, belowView: 0 },
  ])
})

it('keeps the reading position when the line arrives during a load of older messages', async () => {
  const scroll = await renderScrollable()
  act(() => {
    scroll.dispatchEvent(new WheelEvent('wheel', { bubbles: true, deltaY: -1 }))
    scroll.scrollTop -= 200
  })
  await nextFrames()
  const readingAt = scroll.scrollTop
  renderConversation({
    loadingOlder: true,
    pendingDescendantCards: [waitingTodo(1)],
  })
  await nextFrames()

  expect(readingState(scroll, readingAt)).toEqual({
    line: true,
    scrolledUp: true,
    scrollTop: readingAt,
  })
})

it('keeps Question shortcuts active while only the titles are listed', async () => {
  const onAction = vi.fn(() => Promise.resolve(true))
  renderConversation({
    onAction,
    messages: [
      {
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
      },
    ],
    pendingDescendantCards: [1, 2].map(waitingTodo),
  })
  await act(async () => {
    await userEvent.click(
      requireElement(container.querySelector('.pending-cards-line')),
    )
  })
  await act(async () => {
    await userEvent.keyboard('1')
  })

  expect(onAction.mock.calls.length).toBe(1)
})

it('closes the pending list on switching to another conversation', async () => {
  const pendingDescendantCards = [1, 2].map(waitingTodo)
  const listState = () => ({
    expanded: container
      .querySelector('.pending-cards-line')
      ?.getAttribute('aria-expanded'),
    panels: container.querySelectorAll('.pending-cards-panel').length,
  })
  renderConversation({ pendingDescendantCards })
  await act(async () => {
    await userEvent.click(
      requireElement(container.querySelector('.pending-cards-line')),
    )
  })
  const opened = listState()
  renderConversation({ session: child, pendingDescendantCards })
  const states = () => [opened, listState()]

  expect(states()).toEqual([
    { expanded: 'true', panels: 1 },
    { expanded: 'false', panels: 0 },
  ])
})

it('counts the running work in the status band of a pending restart', () => {
  root = createRoot(container)
  act(() => {
    root?.render(
      <ConversationPaneView
        session={{
          ...parent,
          category: 'in_progress',
          activityStatus: 'working',
          restartWhenIdle: true,
        }}
        messages={[]}
        backgroundTasks={[
          {
            id: 'fixture-subagent',
            description: 'Survey the sample retry rules',
            elapsedSeconds: 150,
            kind: 'subagent',
          },
        ]}
        actions={actions}
        loading={false}
        error={null}
        onAction={() => Promise.resolve(true)}
        onSelectSession={() => undefined}
      />,
    )
  })

  expect(
    container.querySelector('.conversation-status-band-counts')?.textContent,
  ).toBe('Subagents (1)')
})

function renderWithPullRequests(
  height: number,
  {
    isMobile = true,
    pendingDescendantCards = [],
  }: { isMobile?: boolean; pendingDescendantCards?: PendingCard[] } = {},
) {
  const width = isMobile ? 390 : 800
  container.style.cssText = `position: fixed; inset: 0 auto auto 0; width: ${String(width)}px; height: ${String(height)}px`
  const pullRequests = Array.from({ length: 9 }, (_, index) => ({
    number: 42 + index,
    state: 'Open' as const,
    owner: 'example-org',
    repo: 'example-service',
    title: `Update service ${String(index)}`,
    url: `https://github.com/example-org/example-service/pull/${String(42 + index)}`,
    headSha: `fixture-head-${String(index)}`,
    ciState: 'Successful' as const,
    isCurrentBranch: index === 0,
  }))
  renderConversation({
    session: {
      ...parent,
      pullRequest: pullRequests[0] ?? null,
      pullRequests,
    },
    messages: [],
    pendingDescendantCards,
    isMobile,
  })
}

function press(selector: string) {
  act(() => {
    requireElement(container.querySelector<HTMLButtonElement>(selector)).click()
  })
}

const sendButton = '.conversation-composer [aria-label="Send message"]'

function boundsOf(selector: string) {
  return requireElement(
    container.querySelector(selector),
  ).getBoundingClientRect()
}

function isInPane(selector: string) {
  const pane = boundsOf('.conversation-pane')
  const bounds = boundsOf(selector)
  return (
    bounds.height > 0 && bounds.top >= pane.top && bounds.bottom <= pane.bottom
  )
}

it('keeps the send button on a very short phone screen with the merge list open', () => {
  renderWithPullRequests(260)
  press('.merge-band-line')
  const snapshot = () => ({
    mergeRows: container.querySelectorAll('.merge-band-row').length,
    sendButtonVisible: isInPane(sendButton),
  })

  expect(snapshot()).toEqual({ mergeRows: 9, sendButtonVisible: true })
})

const phone = { screen: 'phone', isMobile: true, height: 450, rowHeight: 52 }
const desktop = {
  screen: 'desktop',
  isMobile: false,
  height: 800,
  rowHeight: 36,
}
const mergeList = {
  opened: 'the merge list',
  lines: ['.merge-band-line'],
}
const longTodo = {
  opened: 'a long to-do',
  lines: ['.pending-cards-line'],
}
const both = {
  opened: 'the merge list and a long to-do',
  lines: ['.merge-band-line', '.pending-cards-line'],
}

it.each([
  { ...phone, ...mergeList },
  { ...phone, ...longTodo },
  { ...phone, ...both },
  { ...desktop, ...both },
])(
  'cuts no line on a short $screen screen with $opened open',
  ({ isMobile, height, rowHeight, lines: opened }) => {
    // Long enough that the open card does not fit the screen.
    const detail = 'Sample step.\n\n'.repeat(60)
    renderWithPullRequests(height, {
      isMobile,
      pendingDescendantCards: [sampleTodo(parent, 1, { detail })],
    })
    opened.forEach(press)
    // From the top of the screen down.
    const stacked = [
      '.merge-band-line',
      '.pending-cards',
      '.conversation-status-band',
      sendButton,
    ]
    const snapshot = () => ({
      opened: opened.map((selector) =>
        container.querySelector(selector)?.getAttribute('aria-expanded'),
      ),
      mergeLineCut:
        boundsOf('.merge-band-line').bottom >
        boundsOf('.conversation-merge-band-slot').bottom,
      listShorterThanRow: Array.from(
        container.querySelectorAll('.merge-band-list'),
        (list) => list.clientHeight < rowHeight,
      ),
      todoLineCut:
        boundsOf('.pending-cards-line').bottom >
        boundsOf('.pending-cards').bottom,
      outsidePane: stacked.filter((selector) => !isInPane(selector)),
      overlapping: stacked.filter((selector, index) => {
        const next = stacked[index + 1]
        return (
          next !== undefined && boundsOf(selector).bottom > boundsOf(next).top
        )
      }),
    })

    expect(snapshot()).toEqual({
      opened: opened.map(() => 'true'),
      mergeLineCut: false,
      listShorterThanRow: opened.includes('.merge-band-line') ? [false] : [],
      todoLineCut: false,
      outsidePane: [],
      overlapping: [],
    })
  },
)
