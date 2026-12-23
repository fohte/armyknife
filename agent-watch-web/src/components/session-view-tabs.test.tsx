import { act } from 'react'
import { createRoot, type Root } from 'react-dom/client'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'

import { SessionViewTabs } from '#components/session-view-tabs'

const tabs = [
  { id: 'conversation', label: 'Conversation' },
  { id: 'crit', label: 'crit' },
  { id: 'review-document', label: 'Drafts', count: 3 },
]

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
    name: 'moves right from the selected tab',
    activeTabId: 'conversation',
    key: 'ArrowRight',
    expectedTabId: 'crit',
  },
  {
    name: 'wraps right from the last tab',
    activeTabId: 'review-document',
    key: 'ArrowRight',
    expectedTabId: 'conversation',
  },
  {
    name: 'moves left from the selected tab',
    activeTabId: 'crit',
    key: 'ArrowLeft',
    expectedTabId: 'conversation',
  },
  {
    name: 'wraps left from the first tab',
    activeTabId: 'conversation',
    key: 'ArrowLeft',
    expectedTabId: 'review-document',
  },
])('$name', ({ activeTabId, key, expectedTabId }) => {
  const onSelect = vi.fn()
  act(() => {
    root?.render(
      <SessionViewTabs
        tabs={tabs}
        activeTabId={activeTabId}
        onSelect={onSelect}
      />,
    )
  })
  const activeTab = container.querySelector<HTMLButtonElement>(
    `#session-view-tab-${activeTabId}`,
  )
  activeTab?.focus()
  act(() => {
    activeTab?.dispatchEvent(
      new KeyboardEvent('keydown', { key, bubbles: true, cancelable: true }),
    )
  })

  const snapshot = () => ({
    selected: onSelect.mock.calls,
    focusedTabId: document.activeElement?.id,
  })
  expect(snapshot()).toEqual({
    selected: [[expectedTabId]],
    focusedTabId: `session-view-tab-${expectedTabId}`,
  })
})

it('shows shortcut hints without repeating the visible count', () => {
  act(() => {
    root?.render(
      <SessionViewTabs
        tabs={tabs}
        activeTabId="conversation"
        onSelect={() => undefined}
      />,
    )
  })

  expect(
    [...container.querySelectorAll<HTMLButtonElement>('[role="tab"]')].map(
      (tab) => ({ label: tab.textContent, title: tab.title }),
    ),
  ).toEqual([
    { label: 'Conversation', title: 'Conversation (⌥1)' },
    { label: 'crit', title: 'crit (⌥2)' },
    { label: 'Drafts3', title: 'Drafts (⌥3)' },
  ])
})

it('scrolls the selected tab only when its selection or tab order changes', () => {
  const originalScrollIntoView = Object.getOwnPropertyDescriptor(
    HTMLElement.prototype,
    'scrollIntoView',
  )
  const scrollIntoView = vi.fn<() => void>()
  Object.defineProperty(HTMLElement.prototype, 'scrollIntoView', {
    configurable: true,
    value: scrollIntoView,
  })

  try {
    const render = (nextTabs: typeof tabs, activeTabId: string) => {
      act(() => {
        root?.render(
          <SessionViewTabs
            tabs={nextTabs}
            activeTabId={activeTabId}
            onSelect={() => undefined}
          />,
        )
      })
    }

    render(tabs, 'conversation')
    const afterInitialRender = scrollIntoView.mock.calls.length
    render(
      tabs.map((tab) => ({ ...tab, label: `${tab.label} updated` })),
      'conversation',
    )
    const afterRelabel = scrollIntoView.mock.calls.length

    render(tabs, 'crit')
    const afterSelection = scrollIntoView.mock.calls.length

    render([...tabs].reverse(), 'crit')
    const afterReorder = scrollIntoView.mock.calls.length

    function actual() {
      return {
        afterInitialRender,
        afterRelabel,
        afterSelection,
        afterReorder,
      }
    }
    expect(actual()).toEqual({
      afterInitialRender: 1,
      afterRelabel: 1,
      afterSelection: 2,
      afterReorder: 3,
    })
  } finally {
    if (originalScrollIntoView === undefined) {
      Reflect.deleteProperty(HTMLElement.prototype, 'scrollIntoView')
    } else {
      Object.defineProperty(
        HTMLElement.prototype,
        'scrollIntoView',
        originalScrollIntoView,
      )
    }
  }
})
