import { act, useRef } from 'react'
import { createRoot, type Root } from 'react-dom/client'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'

import { useSessionConversationKeyboardActive } from '#components/session-conversation-keyboard-context'
import {
  selectWebUiTab,
  SessionTabHarness,
} from '#components/session-view-tab-fixtures.test'
import { useConversationMessageKeyboardNavigation } from '#components/use-conversation-message-keyboard-navigation'
import { useConversationSelectionReply } from '#components/use-conversation-selection-reply'
import { useOwnMessageKeyboardNavigation } from '#components/use-own-message-keyboard-navigation'
import {
  type OwnMessageSource,
  useOwnMessageMove,
} from '#components/use-own-message-move'

let container: HTMLDivElement
let root: Root | null = null

const ownMessageSource: OwnMessageSource = {
  sessionId: 'sample-session',
  head: 0,
  prefix: [],
  latest: [{ id: 'fixture-own', index: 0, text: 'A message.' }],
  complete: true,
  gap: null,
  read: () => ({
    entries: [{ id: 'fixture-own', index: 0, text: 'A message.' }],
    complete: true,
    gap: null,
  }),
  load: () => Promise.resolve(null),
  open: () => undefined,
  cancel: () => undefined,
  opening: false,
  linkOpening: false,
  interruptions: { current: 0 },
  setError: () => undefined,
}

function ConversationKeyboardSurface() {
  const isConversationTabActive = useSessionConversationKeyboardActive()
  const scrollRef = useRef<HTMLDivElement>(null)
  useConversationMessageKeyboardNavigation({
    isConversationTabActive,
    isMobile: false,
    scrollRef,
  })
  const moves = useOwnMessageMove(scrollRef, ownMessageSource)
  useOwnMessageKeyboardNavigation({
    isConversationTabActive,
    isMobile: false,
    scrollRef,
    source: ownMessageSource,
    moves,
    moveDownToLatest: () => false,
  })
  const selectionReply = useConversationSelectionReply({
    draft: '',
    isConversationTabActive,
    isMobile: false,
    updateDraft: () => undefined,
  })

  return (
    <div ref={scrollRef} className="conversation-scroll" tabIndex={0}>
      <div data-own-message="true" data-message-id="fixture-own" />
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

function render() {
  root = createRoot(container)
  act(() => {
    root?.render(
      <SessionTabHarness>
        <ConversationKeyboardSurface />
      </SessionTabHarness>,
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

it('stops message keyboard navigation and own-message scrolling after leaving Conversation', () => {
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
  const ownNavigationWhileActive = dispatchKey(window, 'ArrowUp', true)
  const activeScrollTargets = [...scrollIntoView.mock.contexts]
  selectWebUiTab(container)
  scrollIntoView.mockClear()
  const messageNavigationWhileInactive = dispatchKey(
    scrollContainer,
    'ArrowDown',
  )
  const ownNavigationWhileInactive = dispatchKey(window, 'ArrowUp', true)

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

it('clears a selection reply after leaving Conversation', () => {
  render()
  const selectedText = container.querySelector(
    '.chat-assistant-message span',
  )?.firstChild
  if (selectedText === null || selectedText === undefined) {
    throw new Error('Expected the assistant message text')
  }
  const range = document.createRange()
  range.selectNodeContents(selectedText)
  act(() => {
    const selection = window.getSelection()
    selection?.removeAllRanges()
    selection?.addRange(range)
    document.dispatchEvent(new Event('selectionchange'))
  })
  const visibleWhileConversationIsActive =
    container
      .querySelector('[data-selection-reply-visible]')
      ?.getAttribute('data-selection-reply-visible') === 'true'

  const webUiTab = requireElement(
    container.querySelector<HTMLButtonElement>('#session-view-tab-web-ui-1'),
  )
  act(() => {
    webUiTab.click()
  })
  const visibleAfterLeavingConversation =
    container
      .querySelector('[data-selection-reply-visible]')
      ?.getAttribute('data-selection-reply-visible') === 'true'

  function actual() {
    return {
      visibleWhileConversationIsActive,
      visibleAfterLeavingConversation,
    }
  }
  function expected() {
    return {
      visibleWhileConversationIsActive: true,
      visibleAfterLeavingConversation: false,
    }
  }
  expect(actual()).toEqual(expected())
})
