import '#index.css'

import { act, type ComponentProps } from 'react'
import { createRoot, type Root } from 'react-dom/client'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import { userEvent } from 'vitest/browser'

import { ConversationPaneView } from '#components/conversation-pane-view'
import { sessionWaitingForCritReview } from '#components/pending-cards-fixtures.test'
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
    expected: ['header', 'pending cards', 'composer'],
  },
  {
    name: 'below the restart banner',
    restartWhenIdle: true,
    overrides: {},
    expected: ['header', 'restart banner', 'pending cards'],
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

it('hides the phone composer while editing a pending card and restores it when the sheet closes', async () => {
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
        sessions={[parent, child]}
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
      requireElement(container.querySelector('.pending-card-row-trigger')),
    )
  })
  await act(async () => {
    await userEvent.click(
      requireElement(document.querySelector('.chat-todo-comment')),
    )
  })
  const hiddenWhileEditing =
    container.querySelector('.conversation-composer') === null
  await act(async () => {
    await userEvent.click(
      requireElement(document.querySelector('.pending-cards-close')),
    )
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

it('leaves Question shortcuts inactive only while the pending list is open', async () => {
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
        sessions={[parent, child]}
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
      requireElement(container.querySelector('.pending-card-row-trigger')),
    )
  })
  await act(async () => {
    await userEvent.keyboard('1')
  })
  const callsWhileListOpen = onAction.mock.calls.length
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
      callsWhileListOpen,
      callsAfterClosingList: onAction.mock.calls.length,
    }
  }

  expect(getKeyboardActionState()).toEqual({
    callsWhileListOpen: 0,
    callsAfterClosingList: 1,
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
        reviewCount: container.querySelectorAll('.pending-card-row').length,
      }
    }
    expect(getRenderedPendingState()).toEqual({
      line: '1 waiting for you1 to-do▾',
      reviewCount: 1,
    })
  },
)

const readingMessages: ChatItem[] = Array.from({ length: 30 }, (_, index) => ({
  type: 'assistant',
  text: `Sample message ${String(index)}`,
}))

function waitingTodo(seq: number): PendingCard {
  return {
    sessionId: parent.id,
    sessionTitle: parent.title,
    own: true,
    item: {
      type: 'todo',
      seq,
      title: `Sample to-do ${String(seq)}`,
      detail: null,
      folded: false,
      addedFolded: false,
      completed: false,
      resolution: null,
      createdAt: '2026-01-01T00:00:00Z',
      comment: null,
    },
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

it('keeps the latest message in view while the rows come, grow, and go', async () => {
  const scroll = await renderScrollable()
  const states = []
  for (const cards of [[], [waitingTodo(1)], [1, 2, 3].map(waitingTodo), []]) {
    renderConversation({ pendingDescendantCards: cards })
    await nextFrames()
    states.push({
      rows: container.querySelectorAll('.pending-card-row').length,
      belowView: Math.round(
        scroll.scrollHeight - scroll.scrollTop - scroll.clientHeight,
      ),
    })
  }

  expect(states).toEqual([
    { rows: 0, belowView: 0 },
    { rows: 1, belowView: 0 },
    { rows: 3, belowView: 0 },
    { rows: 0, belowView: 0 },
  ])
})

it('keeps the reading position when rows arrive during a load of older messages', async () => {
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

  expect(container.querySelectorAll('.pending-card-row').length).toBe(1)
  expect(readingAt).toBeLessThan(scroll.scrollHeight - scroll.clientHeight - 24)
  expect(scroll.scrollTop).toBe(readingAt)
})

it('keeps Question shortcuts active while only the rows are listed', async () => {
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
    pendingDescendantCards: [waitingTodo(1)],
  })
  await act(async () => {
    await userEvent.keyboard('1')
  })

  expect(onAction.mock.calls.length).toBe(1)
})
