import { act, useState } from 'react'
import { createRoot, type Root } from 'react-dom/client'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'

import type { SessionTabReference } from '#components/session-view-tabs'
import { useConversationSessionTabs } from '#components/use-conversation-session-tabs'

const sessionTabs = [{ id: 'conversation' }, { id: 'crit' }]
const noop = () => undefined

function ShortcutHarness({
  showModal,
  sessionId = 'fixture-session',
  tabs = sessionTabs,
  sessionTabRequest = null,
  onSessionTabRequestHandled,
  onSessionViewChange,
}: {
  showModal: boolean
  sessionId?: string
  tabs?: readonly { id: string }[]
  sessionTabRequest?: SessionTabReference | null
  onSessionTabRequestHandled?: () => void
  onSessionViewChange?: (sessionId: string, tabId: string) => void
}) {
  const [selectedTabId, setSelectedTabId] = useState('conversation')
  useConversationSessionTabs({
    sessionId,
    sessionTabs: tabs,
    selectedSessionTabId: selectedTabId,
    selectSessionTab: setSelectedTabId,
    isMobile: false,
    statusPanelOpen: false,
    onCloseStatusPanel: noop,
    ...(onSessionViewChange === undefined ? {} : { onSessionViewChange }),
    sessionTabRequest,
    ...(onSessionTabRequestHandled === undefined
      ? {}
      : { onSessionTabRequestHandled }),
    onOpenCrit: () => undefined,
    onOpenWebUi: () => undefined,
  })

  return (
    <>
      {showModal ? <div aria-modal="true" /> : null}
      <input aria-label="Reply" />
      <output>{selectedTabId}</output>
    </>
  )
}

it('reports a session view only when the session or selected tab changes', () => {
  const onSessionViewChange =
    vi.fn<(sessionId: string, tabId: string) => void>()
  const renderHarness = (sessionId = 'fixture-session') => (
    <ShortcutHarness
      showModal={false}
      sessionId={sessionId}
      onSessionViewChange={(sessionId, tabId) => {
        onSessionViewChange(sessionId, tabId)
      }}
    />
  )

  act(() => {
    root?.render(renderHarness())
  })
  act(() => {
    root?.render(renderHarness())
  })
  const reply = container.querySelector<HTMLInputElement>('input')
  const event = new KeyboardEvent('keydown', {
    key: '™',
    code: 'Digit2',
    altKey: true,
    bubbles: true,
    cancelable: true,
  })
  act(() => {
    reply?.dispatchEvent(event)
  })
  act(() => {
    root?.render(renderHarness('another-fixture-session'))
  })

  expect(onSessionViewChange.mock.calls).toEqual([
    ['fixture-session', 'conversation'],
    ['fixture-session', 'crit'],
    ['another-fixture-session', 'crit'],
  ])
})

let container: HTMLDivElement
let root: Root | null = null

beforeEach(() => {
  vi.stubGlobal('IS_REACT_ACT_ENVIRONMENT', true)
  container = document.createElement('div')
  document.body.append(container)
  root = createRoot(container)
})

afterEach(() => {
  if (root !== null) act(() => root?.unmount())
  root = null
  container.remove()
  vi.unstubAllGlobals()
})

it.each([
  {
    name: 'ignores an active IME composition',
    showModal: false,
    tabs: sessionTabs,
    isComposing: true,
    legacyImeKey: false,
  },
  {
    name: 'ignores the legacy IME composition key',
    showModal: false,
    tabs: sessionTabs,
    isComposing: false,
    legacyImeKey: true,
  },
  {
    name: 'ignores shortcuts while a modal is open',
    showModal: true,
    tabs: sessionTabs,
    isComposing: false,
    legacyImeKey: false,
  },
  {
    name: 'ignores a shortcut with no matching tab',
    showModal: false,
    tabs: [{ id: 'conversation' }],
    isComposing: false,
    legacyImeKey: false,
  },
])('$name', ({ showModal, tabs, isComposing, legacyImeKey }) => {
  act(() => {
    root?.render(<ShortcutHarness showModal={showModal} tabs={tabs} />)
  })
  const reply = container.querySelector<HTMLInputElement>('input')
  const event = new KeyboardEvent('keydown', {
    key: '™',
    code: 'Digit2',
    altKey: true,
    isComposing,
    bubbles: true,
    cancelable: true,
  })
  if (legacyImeKey) {
    Object.defineProperty(event, 'keyCode', { value: 229 })
  }
  act(() => {
    reply?.dispatchEvent(event)
  })

  const result = () => ({
    selectedTabId: container.querySelector('output')?.textContent,
    defaultPrevented: event.defaultPrevented,
  })
  expect(result()).toEqual({
    selectedTabId: 'conversation',
    defaultPrevented: false,
  })
})

it('selects a requested tab after its session mounts', () => {
  const onSessionTabRequestHandled = vi.fn()
  act(() => {
    root?.render(
      <ShortcutHarness
        showModal={false}
        sessionTabRequest={{ sessionId: 'fixture-session', tabId: 'crit' }}
        onSessionTabRequestHandled={onSessionTabRequestHandled}
      />,
    )
  })

  const snapshot = () => ({
    selectedTabId: container.querySelector('output')?.textContent,
    requestHandled: onSessionTabRequestHandled.mock.calls,
  })
  expect(snapshot()).toEqual({
    selectedTabId: 'crit',
    requestHandled: [[]],
  })
})

it('does not consume Alt+1 when Conversation is the only tab', () => {
  act(() => {
    root?.render(
      <ShortcutHarness showModal={false} tabs={[{ id: 'conversation' }]} />,
    )
  })
  const reply = container.querySelector<HTMLInputElement>('input')
  const event = new KeyboardEvent('keydown', {
    key: '¡',
    code: 'Digit1',
    altKey: true,
    bubbles: true,
    cancelable: true,
  })
  act(() => {
    reply?.dispatchEvent(event)
  })

  const result = () => ({
    selectedTabId: container.querySelector('output')?.textContent,
    defaultPrevented: event.defaultPrevented,
  })
  expect(result()).toEqual({
    selectedTabId: 'conversation',
    defaultPrevented: false,
  })
})

it.each(['session', 'crit', 'web UI'] as const)(
  'closes the phone status panel when opening a %s tab',
  (action) => {
    const onCloseStatusPanel = vi.fn<() => void>()
    function MobileHarness() {
      const [selectedTabId, setSelectedTabId] = useState('conversation')
      const selectCrit = () => {
        setSelectedTabId('crit')
      }
      const { openSessionView, openCrit, openWebUi } =
        useConversationSessionTabs({
          sessionId: 'fixture-session',
          sessionTabs,
          selectedSessionTabId: selectedTabId,
          selectSessionTab: setSelectedTabId,
          isMobile: true,
          statusPanelOpen: true,
          onCloseStatusPanel,
          sessionTabRequest: null,
          onOpenCrit: selectCrit,
          onOpenWebUi: selectCrit,
        })

      return (
        <>
          <button
            type="button"
            onClick={() => {
              if (action === 'session') openSessionView('crit')
              if (action === 'crit') openCrit()
              if (action === 'web UI') {
                openWebUi({ id: 'fixture-web-ui' }, '/')
              }
            }}
          >
            Open tab
          </button>
          <output>{selectedTabId}</output>
        </>
      )
    }

    act(() => {
      root?.render(<MobileHarness />)
    })
    act(() => {
      container.querySelector('button')?.click()
    })

    const result = () => ({
      selectedTabId: container.querySelector('output')?.textContent,
      statusPanelCloseCalls: onCloseStatusPanel.mock.calls,
    })
    expect(result()).toEqual({
      selectedTabId: 'crit',
      statusPanelCloseCalls: [[]],
    })
  },
)
