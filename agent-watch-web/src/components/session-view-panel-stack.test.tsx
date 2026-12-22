import { act, useRef, useState } from 'react'
import { createRoot, type Root } from 'react-dom/client'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import { userEvent } from 'vitest/browser'

import { useSessionConversationKeyboardActive } from '#components/session-conversation-keyboard-context'
import { SessionViewPanelStack } from '#components/session-view-panel-stack'
import { useConversationMessageKeyboardNavigation } from '#components/use-conversation-message-keyboard-navigation'
import { useConversationSelectionReply } from '#components/use-conversation-selection-reply'
import { useOwnMessageKeyboardNavigation } from '#components/use-own-message-keyboard-navigation'

let container: HTMLDivElement
let root: Root | null = null

function ConversationKeyboardSurface() {
  const isConversationTabActive = useSessionConversationKeyboardActive()
  const scrollRef = useRef<HTMLDivElement>(null)
  useConversationMessageKeyboardNavigation({
    isConversationTabActive,
    isMobile: false,
    scrollRef,
  })
  useOwnMessageKeyboardNavigation({
    isConversationTabActive,
    isMobile: false,
    scrollRef,
  })
  const selectionReply = useConversationSelectionReply({
    draft: '',
    isConversationTabActive,
    isMobile: false,
    updateDraft: () => undefined,
  })

  return (
    <div ref={scrollRef} className="conversation-scroll" tabIndex={0}>
      <div data-own-message="true" />
      <div className="chat-user-group">
        <div className="message-actions-toolbar">
          <button type="button">Message action</button>
        </div>
      </div>
      <div className="chat-assistant-message">
        <span>Selected text remains in the hidden conversation.</span>
      </div>
      <output
        data-selection-reply-visible={String(selectionReply.position !== null)}
      />
    </div>
  )
}

function SessionTabsHarness() {
  const [activeTabId, setActiveTabId] = useState('conversation')
  return (
    <SessionViewPanelStack
      tabs={[
        { id: 'conversation', label: 'Conversation' },
        { id: 'web-ui-1', label: 'web UI' },
      ]}
      activeTabId={activeTabId}
      visitedTabIds={new Set(['conversation', 'web-ui-1'])}
      panels={[{ id: 'web-ui-1', content: <div>Web UI</div> }]}
      onSelect={setActiveTabId}
    >
      <ConversationKeyboardSurface />
    </SessionViewPanelStack>
  )
}

function render() {
  root = createRoot(container)
  act(() => {
    root?.render(<SessionTabsHarness />)
  })
}

async function selectWebUiTab() {
  await act(async () => {
    await userEvent.click(
      requireElement(
        container.querySelector<HTMLButtonElement>(
          '#session-view-tab-web-ui-1',
        ),
      ),
    )
  })
}

function requireElement<T extends Element>(element: T | null): T {
  if (element === null) throw new Error('Expected element was not rendered')
  return element
}

function dispatchKey(target: EventTarget, key: string, altKey = false) {
  const event = new KeyboardEvent('keydown', {
    key,
    altKey,
    bubbles: true,
    cancelable: true,
  })
  act(() => {
    target.dispatchEvent(event)
  })
  return event
}

beforeEach(() => {
  vi.stubGlobal('IS_REACT_ACT_ENVIRONMENT', true)
  container = document.createElement('div')
  document.body.append(container)
})

afterEach(() => {
  if (root !== null) act(() => root?.unmount())
  root = null
  window.getSelection()?.removeAllRanges()
  vi.restoreAllMocks()
  vi.unstubAllGlobals()
  container.remove()
})

it('stops message keyboard navigation and own-message scrolling after leaving Conversation', async () => {
  render()
  const scrollContainer = requireElement(
    container.querySelector<HTMLDivElement>('.conversation-scroll'),
  )
  const ownMessage = requireElement(
    container.querySelector<HTMLElement>('[data-own-message="true"]'),
  )
  const messageAction = requireElement(
    container.querySelector<HTMLButtonElement>(
      '.message-actions-toolbar button',
    ),
  )
  const messageGroup = requireElement(
    container.querySelector<HTMLElement>('.chat-user-group'),
  )
  const scrollIntoView = vi
    .spyOn(HTMLElement.prototype, 'scrollIntoView')
    .mockImplementation(() => undefined)
  vi.spyOn(scrollContainer, 'matches').mockImplementation(
    (selector) => selector === ':focus-visible',
  )

  const messageNavigationWhileActive = dispatchKey(scrollContainer, 'ArrowDown')
  const ownNavigationWhileActive = dispatchKey(window, 'ArrowDown', true)
  const activeScrollTargets = [...scrollIntoView.mock.contexts]
  await selectWebUiTab()
  scrollIntoView.mockClear()
  const messageNavigationWhileInactive = dispatchKey(
    scrollContainer,
    'ArrowDown',
  )
  const ownNavigationWhileInactive = dispatchKey(window, 'ArrowDown', true)

  function actual() {
    return {
      messageNavigation: [
        messageNavigationWhileActive.defaultPrevented,
        messageNavigationWhileInactive.defaultPrevented,
      ],
      ownNavigation: [
        ownNavigationWhileActive.defaultPrevented,
        ownNavigationWhileInactive.defaultPrevented,
      ],
      activeScrollTargets,
      inactiveScrollTargets: scrollIntoView.mock.contexts,
      ownMessageHighlighted:
        ownMessage.getAttribute('data-own-message-highlighted') === 'true',
      messageActionConnected: messageAction.isConnected,
    }
  }
  function expected() {
    return {
      messageNavigation: [true, false],
      ownNavigation: [true, false],
      activeScrollTargets: [messageGroup, ownMessage],
      inactiveScrollTargets: [],
      ownMessageHighlighted: false,
      messageActionConnected: true,
    }
  }
  expect(actual()).toEqual(expected())
})

it('does not offer a selection reply for text in the hidden conversation', async () => {
  render()
  await selectWebUiTab()
  const selectedText = requireElement(
    container.querySelector('.chat-assistant-message span')?.firstChild ?? null,
  )
  const range = document.createRange()
  range.selectNodeContents(selectedText)
  act(() => {
    const selection = window.getSelection()
    selection?.removeAllRanges()
    selection?.addRange(range)
    document.dispatchEvent(new Event('selectionchange'))
  })

  function actual() {
    return container
      .querySelector('[data-selection-reply-visible]')
      ?.getAttribute('data-selection-reply-visible')
  }
  expect(actual()).toBe('false')
})
