import { act } from 'react'
import { createRoot, type Root } from 'react-dom/client'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'

import { SessionTreePanel } from '#components/session-tree-panel'
import type { SessionTreeNode } from '#types'

const sessions: SessionTreeNode[] = [
  {
    id: 'root',
    parentId: null,
    engine: 'claude',
    workType: null,
    workTypeDisplay: { icon: 'ellipsis', color: null },
    category: 'done',
    isActive: true,
    kind: null,
    title: 'Root session',
    preview: null,
    elapsedSeconds: 300,
    task: null,
    repo: 'sample/repo',
    vibeMode: { mode: 'enabled' },
    pullRequest: null,
  },
  {
    id: 'active-child',
    parentId: 'root',
    engine: 'codex',
    workType: 'development',
    workTypeDisplay: { icon: 'code', color: '#0c2238' },
    category: 'needs_action',
    isActive: true,
    kind: 'Question',
    title: 'Active child',
    preview: 'Needs an answer',
    elapsedSeconds: 8,
    task: {
      id: 'task-id',
      number: 17,
      title: 'Sample task',
      priority: null,
    },
    repo: 'sample/other-repo',
    vibeMode: { mode: 'inherited', parentTitle: 'Root session' },
    pullRequest: null,
  },
  {
    id: 'ended-child',
    parentId: 'active-child',
    engine: 'claude',
    workType: 'PM',
    workTypeDisplay: { icon: 'organization', color: null },
    category: 'done',
    isActive: false,
    kind: null,
    title: 'Ended child',
    preview: null,
    elapsedSeconds: 3_600,
    task: null,
    repo: 'sample/other-repo',
    vibeMode: { mode: 'disabled' },
    pullRequest: null,
  },
]

let container: HTMLDivElement
let root: Root | null = null

function renderTree(
  onSelectSession = vi.fn(),
  size: 'desktop' | 'phone' = 'desktop',
) {
  root = createRoot(container)
  act(() => {
    root?.render(
      <SessionTreePanel
        sessions={sessions}
        size={size}
        selectedSessionId="root"
        onSelectSession={onSelectSession}
      />,
    )
  })
  return onSelectSession
}

beforeEach(() => {
  vi.stubGlobal('IS_REACT_ACT_ENVIRONMENT', true)
  container = document.createElement('div')
  document.body.append(container)
})

afterEach(() => {
  if (root !== null) act(() => root?.unmount())
  root = null
  container.remove()
  vi.restoreAllMocks()
  vi.useRealTimers()
  vi.unstubAllGlobals()
})

it.each([
  { name: 'takes back', restoreFocus: true, focused: true },
  { name: 'leaves', restoreFocus: false, focused: false },
])('$name the focus it had on mount', ({ restoreFocus, focused }) => {
  root = createRoot(container)
  act(() => {
    root?.render(
      <SessionTreePanel
        sessions={sessions}
        size="desktop"
        selectedSessionId="root"
        onSelectSession={() => undefined}
        restoreFocus={restoreFocus}
        viewState={{
          expandedSessionIds: [],
          focusedSessionId: 'root',
          treeHasFocus: true,
        }}
      />,
    )
  })

  expect(
    document.activeElement === container.querySelector('[role="tree"]'),
  ).toBe(focused)
})

it('advances elapsed time without a panel interval', async () => {
  vi.useFakeTimers()
  vi.setSystemTime(new Date('2026-11-10T00:00:00.000Z'))
  const intervalSpy = vi.spyOn(window, 'setInterval')
  renderTree()

  const before = Array.from(
    container.querySelectorAll<HTMLElement>('.session-age'),
    (element) => element.textContent,
  )
  await act(async () => {
    await vi.advanceTimersByTimeAsync(1_000)
  })
  const after = Array.from(
    container.querySelectorAll<HTMLElement>('.session-age'),
    (element) => element.textContent,
  )

  const snapshot = () => ({
    before,
    after,
    intervalCount: intervalSpy.mock.calls.length,
  })
  expect(snapshot()).toEqual({
    before: ['5m', '8s', '1h'],
    after: ['5m', '9s', '1h'],
    intervalCount: 1,
  })
})

it('clears the shared interval when the tree releases its clock subscription', () => {
  vi.useFakeTimers()
  const intervalSpy = vi.spyOn(window, 'setInterval')
  renderTree()
  const activeTimersBeforeUnmount = vi.getTimerCount()

  act(() => {
    root?.unmount()
  })
  root = null

  const snapshot = () => ({
    createdIntervals: intervalSpy.mock.calls.length,
    activeTimersBeforeUnmount,
    activeTimersAfterUnmount: vi.getTimerCount(),
  })
  expect(snapshot()).toEqual({
    createdIntervals: 1,
    activeTimersBeforeUnmount: 1,
    activeTimersAfterUnmount: 0,
  })
})

function treeRows() {
  return Array.from(container.querySelectorAll('[role="treeitem"]'), (row) => ({
    title: row.querySelector('.session-tree-title')?.textContent,
    status: row.querySelector('[role="img"]')?.getAttribute('aria-label'),
    age: row.querySelector('.session-age')?.textContent,
    level: row.getAttribute('aria-level'),
    selected: row.getAttribute('aria-selected'),
    ended: row.classList.contains('is-ended'),
  }))
}

it('shows the status, title and age of every session, including ended ones', () => {
  renderTree()

  expect(treeRows()).toEqual([
    {
      title: 'Root session',
      status: 'Done',
      age: '5m',
      level: '1',
      selected: 'true',
      ended: false,
    },
    {
      title: 'Active child',
      status: 'Question',
      age: '8s',
      level: '2',
      selected: 'false',
      ended: false,
    },
    {
      title: 'Ended child',
      status: 'Done',
      age: '1h',
      level: '3',
      selected: 'false',
      ended: true,
    },
  ])
})

it('collapses and expands a session by its caret without opening it', () => {
  const onSelectSession = renderTree()
  const titles = () => treeRows().map((row) => row.title)
  const pressCaret = () => {
    act(() => {
      container.querySelector<HTMLButtonElement>('.session-tree-caret')?.click()
    })
  }

  pressCaret()
  const collapsed = titles()
  pressCaret()

  const snapshot = () => ({
    collapsed,
    expanded: titles(),
    opened: onSelectSession.mock.calls,
  })
  expect(snapshot()).toEqual({
    collapsed: ['Root session'],
    expanded: ['Root session', 'Active child', 'Ended child'],
    opened: [],
  })
})

it('opens an active row with Enter and does not open an ended row by click', () => {
  const onSelectSession = renderTree()
  const tree = container.querySelector<HTMLDivElement>('[role="tree"]')
  const endedRow = container.querySelector<HTMLElement>(
    '#session-tree-row-ended-child',
  )

  act(() => {
    tree?.focus()
    tree?.dispatchEvent(
      new KeyboardEvent('keydown', { key: 'j', bubbles: true }),
    )
  })
  act(() => {
    tree?.dispatchEvent(
      new KeyboardEvent('keydown', { key: 'Enter', bubbles: true }),
    )
  })
  act(() => endedRow?.click())

  expect(onSelectSession.mock.calls).toEqual([['active-child']])
})

// The tree scrolls with the whole info column, so a key move must bring the row
// into view itself.
it('scrolls the row selected by key into view', () => {
  const scrolls: { id: string; options: unknown }[] = []
  vi.spyOn(Element.prototype, 'scrollIntoView').mockImplementation(function (
    this: Element,
    options,
  ) {
    scrolls.push({ id: this.id, options })
  })
  renderTree()

  act(() => {
    container
      .querySelector('[role="tree"]')
      ?.dispatchEvent(new KeyboardEvent('keydown', { key: 'j', bubbles: true }))
  })

  expect(scrolls).toEqual([
    { id: 'session-tree-row-active-child', options: { block: 'nearest' } },
  ])
})
