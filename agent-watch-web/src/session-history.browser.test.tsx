import { act } from 'react'
import { createRoot, type Root } from 'react-dom/client'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import { userEvent } from 'vitest/browser'

import { useSessionHistory } from '#session-history'

let container: HTMLDivElement
let root: Root | null = null
let historyState: ReturnType<typeof useSessionHistory> | null = null
let initialUrl: string
let initialHistoryState: unknown

function SessionHistoryHarness() {
  historyState = useSessionHistory()
  return (
    <button
      type="button"
      onClick={() => {
        historyState?.navigateToMessage(
          'fixture-target-session',
          'fixture-message',
        )
      }}
    >
      Open linked message
    </button>
  )
}

beforeEach(() => {
  vi.stubGlobal('IS_REACT_ACT_ENVIRONMENT', true)
  container = document.createElement('div')
  document.body.append(container)
  initialUrl = window.location.href
  initialHistoryState = window.history.state
  const url = new URL(window.location.href)
  url.search = '?session=fixture-current-session'
  window.history.replaceState({}, '', url)
})

afterEach(() => {
  if (root !== null) act(() => root?.unmount())
  root = null
  historyState = null
  window.history.replaceState(initialHistoryState, '', initialUrl)
  container.remove()
  vi.unstubAllGlobals()
})

function renderHarness() {
  root = createRoot(container)
  act(() => {
    root?.render(<SessionHistoryHarness />)
  })
}

it.each([
  {
    screen: 'a linked message',
    search: 'session=fixture-session&message=fixture-message',
    state: {
      selectedId: 'fixture-session',
      messageId: 'fixture-message',
      conversationOpen: true,
      itemOpen: false,
      newSessionMode: null,
    },
  },
  {
    screen: 'an item',
    search: 'session=fixture-session&screen=item',
    state: {
      selectedId: 'fixture-session',
      messageId: null,
      conversationOpen: false,
      itemOpen: true,
      newSessionMode: null,
    },
  },
  {
    screen: 'the new session form',
    search: 'newSession=form',
    state: {
      selectedId: null,
      messageId: null,
      conversationOpen: false,
      itemOpen: false,
      newSessionMode: 'form',
    },
  },
])('reads $screen from a URL with view=board', ({ search, state }) => {
  window.history.replaceState({}, '', `?view=board&${search}`)
  renderHarness()

  const snapshot = () => ({
    selectedId: historyState?.selectedId,
    messageId: historyState?.messageId,
    conversationOpen: historyState?.conversationOpen,
    itemOpen: historyState?.itemOpen,
    newSessionMode: historyState?.newSessionMode,
  })
  expect(snapshot()).toEqual(state)
})

it.each([
  {
    screen: 'conversation',
    back: 'backToInbox' as const,
  },
  {
    screen: 'item',
    back: 'backFromItem' as const,
  },
])(
  'goes back in history from the $screen over an entry saved with a view',
  ({ screen, back }) => {
    window.history.replaceState(
      {
        agentWatchSessionHistory: {
          previousNavigation: {
            selectedId: 'fixture-current-session',
            messageId: null,
            view: 'inbox',
            conversationOpen: false,
          },
        },
      },
      '',
      `?session=fixture-current-session&screen=${screen}`,
    )
    const historyBack = vi
      .spyOn(window.history, 'back')
      .mockImplementation(() => undefined)
    renderHarness()

    act(() => {
      historyState?.[back]()
    })

    expect(historyBack.mock.calls).toEqual([[]])
    historyBack.mockRestore()
  },
)

it('retries the linked-message request when the same link is opened again', async () => {
  root = createRoot(container)
  act(() => {
    root?.render(<SessionHistoryHarness />)
  })
  const button = container.querySelector('button')
  if (button === null) throw new Error('Expected the navigation button')

  await userEvent.click(button)
  await userEvent.click(button)

  const snapshot = () => ({
    selectedId: historyState?.selectedId,
    messageId: historyState?.messageId,
    linkedMessageRequestId: historyState?.linkedMessageRequestId,
    urlSession: new URL(window.location.href).searchParams.get('session'),
    urlMessage: new URL(window.location.href).searchParams.get('message'),
  })
  expect(snapshot()).toEqual({
    selectedId: 'fixture-target-session',
    messageId: 'fixture-message',
    linkedMessageRequestId: 2,
    urlSession: 'fixture-target-session',
    urlMessage: 'fixture-message',
  })
})
