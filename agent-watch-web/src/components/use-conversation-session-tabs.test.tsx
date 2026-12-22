import { act, useState } from 'react'
import { createRoot, type Root } from 'react-dom/client'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'

import { useConversationSessionTabs } from '#components/use-conversation-session-tabs'

const sessionTabs = [{ id: 'conversation' }, { id: 'crit' }]

function ShortcutHarness({
  showModal,
  tabs = sessionTabs,
  sessionTabRequest = null,
  onSessionTabRequestHandled,
}: {
  showModal: boolean
  tabs?: readonly { id: string }[]
  sessionTabRequest?: { sessionId: string; tabId: string } | null
  onSessionTabRequestHandled?: () => void
}) {
  const [selectedTabId, setSelectedTabId] = useState('conversation')
  useConversationSessionTabs({
    sessionId: 'fixture-session',
    sessionTabs: tabs,
    selectedSessionTabId: selectedTabId,
    selectSessionTab: setSelectedTabId,
    isMobile: false,
    statusPanelOpen: false,
    onCloseStatusPanel: () => undefined,
    sessionTabRequest,
    onSessionTabRequestHandled,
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
