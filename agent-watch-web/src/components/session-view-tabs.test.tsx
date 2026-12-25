import '#index.css'

import { act } from 'react'
import { createRoot, type Root } from 'react-dom/client'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import { userEvent } from 'vitest/browser'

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

function renderTabs() {
  act(() => {
    root?.render(
      <SessionViewTabs
        tabs={tabs}
        activeTabId="conversation"
        onSelect={() => undefined}
      />,
    )
  })
  return [...container.querySelectorAll('button')]
}

function readStyle(tab: HTMLElement) {
  const style = getComputedStyle(tab)
  const count = tab.querySelector('.session-view-tab-count')
  return {
    outline: style.outlineStyle,
    background: style.backgroundColor,
    color: style.color,
    count: count === null ? undefined : getComputedStyle(count).color,
  }
}

const transparent = 'rgba(0, 0, 0, 0)'
const bright = 'rgb(250, 250, 250)'
const countColor = 'rgb(251, 191, 36)'

const selectedStyle = {
  outline: 'none',
  background: transparent,
  color: bright,
  count: undefined,
}
const restingStyle = { ...selectedStyle, color: 'rgb(161, 161, 170)' }
const countedStyle = { ...restingStyle, count: countColor }
const focusedStyle = { ...selectedStyle, background: 'rgb(63, 63, 70)' }
const restingStyles = [selectedStyle, restingStyle, countedStyle]

it('lights up a tab instead of outlining it while the keyboard focuses it', async () => {
  const buttons = renderTabs()

  const readAll = () => buttons.map(readStyle)
  const before = readAll()
  // Tab would otherwise resume from where an earlier test left the focus.
  container.tabIndex = -1
  container.focus()
  const whileFocused: ReturnType<typeof readAll>[] = []
  for (let index = 0; index < buttons.length; index += 1) {
    await act(async () => userEvent.tab())
    whileFocused.push(readAll())
  }

  const actual = () => ({ before, whileFocused })
  expect(actual()).toEqual({
    before: restingStyles,
    whileFocused: [
      [focusedStyle, restingStyle, countedStyle],
      [selectedStyle, focusedStyle, countedStyle],
      [selectedStyle, restingStyle, { ...focusedStyle, count: countColor }],
    ],
  })
})

it('leaves the tabs as they are after a mouse click', async () => {
  const buttons = renderTabs()

  const afterClicks = []
  for (const button of buttons) {
    await act(async () => userEvent.click(button))
    afterClicks.push(buttons.map(readStyle))
  }

  expect(afterClicks).toEqual([restingStyles, restingStyles, restingStyles])
})

it('widens each tab by 8px without moving its text or underline in the tab list', () => {
  const buttons = renderTabs()
  const list = container.querySelector('[role="tablist"]')
  if (!list) throw new Error('Expected a tab list')
  const listRect = list.getBoundingClientRect()
  let previousTextRight = listRect.left
  const layout = buttons.map((button) => {
    const label = button.querySelector('.session-view-tab-label')
    const first = label?.firstElementChild
    const last = label?.lastElementChild
    if (!label || !first || !last) throw new Error('Expected a tab label')
    const outer = button.getBoundingClientRect()
    const underline = label.getBoundingClientRect()
    const textLeft = first.getBoundingClientRect().left
    const textRight = last.getBoundingClientRect().right
    const fromPreviousText = Math.round(textLeft - previousTextRight)
    previousTextRight = textRight
    return {
      fromPreviousText,
      underlineAboveListBottom: Math.round(listRect.bottom - underline.bottom),
      leftOfText: Math.round(textLeft - outer.left),
      rightOfText: Math.round(outer.right - textRight),
      underlineBeforeText: Math.round(textLeft - underline.left),
      underlineAfterText: Math.round(underline.right - textRight),
      underlineWidth: getComputedStyle(label).borderBottomWidth,
      underlineColor: getComputedStyle(label).borderBottomColor,
    }
  })

  const expected = {
    leftOfText: 8,
    rightOfText: 8,
    underlineBeforeText: 0,
    underlineAfterText: 0,
    underlineWidth: '2px',
    // The 1px bottom border of the tab list.
    underlineAboveListBottom: 1,
  }
  const unselected = {
    ...expected,
    fromPreviousText: 22,
    underlineColor: transparent,
  }
  expect(layout).toEqual([
    { ...expected, fromPreviousText: 24, underlineColor: bright },
    unselected,
    unselected,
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
