import '#index.css'

import { act } from 'react'
import { createRoot, type Root } from 'react-dom/client'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import { userEvent } from 'vitest/browser'

import { InboxView } from '#components/inbox-view'
import { sessionInboxItems } from '#inbox-items'
import type { Session, UntilDoneTarget } from '#types'

let container: HTMLDivElement
let root: Root | null = null

const baseInboxProps = {
  sort: 'priority' as const,
  sortStorageAvailable: true,
  onSortChange: () => undefined,
  sessions: [],
  selectedId: null,
  loaded: true,
  error: null,
  connectionError: null,
  lastUpdatedAt: 0,
  onSelect: () => undefined,
  laterExpanded: false,
  onToggleLater: () => undefined,
  onToggleToday: () => undefined,
  isMobile: false,
  doneExpanded: false,
  onToggleDone: () => undefined,
}

beforeEach(() => {
  vi.stubGlobal('IS_REACT_ACT_ENVIRONMENT', true)
  container = document.createElement('div')
  container.style.width = '320px'
  document.body.append(container)
  root = createRoot(container)
  act(() => {
    root?.render(<InboxView {...baseInboxProps} />)
  })
})

afterEach(() => {
  if (root !== null) act(() => root?.unmount())
  root = null
  container.remove()
  vi.restoreAllMocks()
  vi.unstubAllGlobals()
})

it('wraps the keyboard shortcuts in a narrow Inbox footer', () => {
  container.style.width = '100px'
  const footer = container.querySelector<HTMLElement>('.inbox-footer')
  if (footer === null) throw new Error('Inbox shortcut footer was not rendered')

  const snapshot = () => ({
    overflowsHorizontally: footer.scrollWidth > footer.clientWidth,
    wraps:
      new Set(
        Array.from(
          footer.children,
          (child) => child.getBoundingClientRect().top,
        ),
      ).size > 1,
    growsToFit: footer.clientHeight > 32,
  })

  expect(snapshot()).toEqual({
    overflowsHorizontally: false,
    wraps: true,
    growsToFit: true,
  })
})

it('insets the iPhone Later group without horizontal overflow at 390 pixels', () => {
  const target: UntilDoneTarget = {
    id: 'https://example.test/fixture-org/repo/pull/25',
    kind: 'github_pull_request',
    reference: 'https://example.test/fixture-org/repo/pull/25',
    title: 'A long pull request title that should truncate within the frame',
    url: 'https://example.test/fixture-org/repo/pull/25',
    state: 'waiting',
  }
  const session: Session = {
    id: 'fixture-phone-wait-session',
    category: 'later',
    isPaused: false,
    kind: null,
    title: 'Continue after the pull request is ready',
    preview: null,
    elapsedSeconds: 60,
    unread: false,
    task: null,
    repo: 'fixture-org/repo',
    project: 'fixture project',
    parent: null,
    ancestorSessionIds: [],
    pullRequest: null,
    untilDone: { waiting: true, targets: [target] },
  }
  container.style.width = '390px'
  act(() => {
    root?.render(
      <div
        className="story-mobile-layout"
        data-layout="mobile"
        style={{ width: '390px', height: '844px', display: 'flex' }}
      >
        <InboxView
          {...baseInboxProps}
          sessions={[session]}
          laterExpanded
          isMobile
        />
      </div>,
    )
  })

  const scrollArea = container.querySelector<HTMLElement>('.inbox-scroll-area')
  const group = container.querySelector<HTMLElement>('.later-group')
  if (scrollArea === null || group === null) {
    throw new Error('The iPhone Later group was not rendered')
  }
  const snapshot = () => ({
    inset: Math.round(
      group.getBoundingClientRect().left -
        scrollArea.getBoundingClientRect().left,
    ),
    widthMatchesInsets:
      Math.abs(
        group.getBoundingClientRect().width - (scrollArea.clientWidth - 20),
      ) <= 1,
    marginTop: getComputedStyle(group).marginTop,
    marginBottom: getComputedStyle(group).marginBottom,
    overflowsHorizontally: scrollArea.scrollWidth > scrollArea.clientWidth,
  })

  expect(snapshot()).toEqual({
    inset: 10,
    widthMatchesInsets: true,
    marginTop: '8px',
    marginBottom: '8px',
    overflowsHorizontally: false,
  })
})

it.each<{ name: string; category: Session['category']; topBorder: string }>([
  {
    name: 'leaves the line above Later to the last item row',
    category: 'needs_action',
    topBorder: '0px',
  },
  {
    name: 'draws the line above Later when there are no items',
    category: 'later',
    topBorder: '1px',
  },
])('$name on the iPhone', ({ category, topBorder }) => {
  const session: Session = {
    id: 'fixture-line-session',
    category,
    isPaused: false,
    kind: null,
    title: 'Revisit the fictional retry policy',
    preview: null,
    elapsedSeconds: 60,
    unread: false,
    task: null,
    repo: 'fixture-org/repo',
    project: 'fixture project',
    parent: null,
    ancestorSessionIds: [],
    pullRequest: null,
    waitingItems: [{ kind: 'Question', since: '2026-06-01T12:00:00Z' }],
  }
  act(() => {
    root?.render(
      <div className="agent-watch-shell" data-layout="mobile">
        <InboxView {...baseInboxProps} sessions={[session]} isMobile />
      </div>,
    )
  })

  const laterTopBorder = () => {
    const row = container.querySelector('.later-collapsed-row')
    return row === null ? null : getComputedStyle(row).borderTopWidth
  }
  expect(laterTopBorder()).toBe(topBorder)
})

it('draws the folded rows as designed inside the iPhone shell', () => {
  const laterSession: Session = {
    id: 'fixture-later-session',
    category: 'later',
    isPaused: false,
    kind: null,
    title: 'Revisit the fictional retry policy',
    preview: null,
    elapsedSeconds: 60,
    unread: false,
    task: null,
    repo: 'fixture-org/repo',
    project: 'fixture project',
    parent: null,
    ancestorSessionIds: [],
    pullRequest: null,
  }
  const doneSession: Session = {
    ...laterSession,
    id: 'fixture-done-session',
    category: 'done',
  }
  act(() => {
    root?.render(
      <div className="agent-watch-shell" data-layout="mobile">
        <InboxView
          {...baseInboxProps}
          sessions={[laterSession, doneSession]}
          laterExpanded
          doneExpanded
          isMobile
        />
      </div>,
    )
  })

  const styleOf = (selector: string) => {
    const element = container.querySelector(selector)
    if (element === null) throw new Error(`${selector} was not rendered`)
    return getComputedStyle(element)
  }
  const snapshot = () => ({
    laterFontSize: styleOf('.later-collapsed-row').fontSize,
    doneFontSize: styleOf('.done-toggle').fontSize,
    doneColor: styleOf('.done-toggle').color,
    closeAllFontSize: styleOf('.inbox-close-all').fontSize,
    firstLaterRowTopBorder: styleOf('.later-session-list > .session-list-item')
      .borderTopWidth,
    firstDoneRowTopBorder: styleOf('.done-section .session-list-item')
      .borderTopWidth,
  })

  expect(snapshot()).toEqual({
    laterFontSize: '12.5px',
    doneFontSize: '12.5px',
    doneColor: 'rgb(212, 212, 216)',
    closeAllFontSize: '11.5px',
    firstLaterRowTopBorder: '0px',
    firstDoneRowTopBorder: '0px',
  })
})

it('uses the regular selected and hover backgrounds for failed wait rows', async () => {
  const failedSession: Session = {
    id: 'fixture-failed-session',
    category: 'needs_action',
    isPaused: false,
    kind: 'Question',
    title: 'Resolve the fictional pull request failure',
    preview: null,
    elapsedSeconds: 60,
    unread: false,
    task: null,
    repo: 'fixture-org/repo',
    project: 'fixture project',
    parent: null,
    ancestorSessionIds: [],
    pullRequest: null,
    waitingItems: [{ kind: 'Question', since: '2026-06-01T12:00:00Z' }],
    untilDoneNeedsAction: true,
    untilDoneResult: {
      outcome: 'failed',
      taskId: 'fixture-wait-task',
      targets: [
        {
          id: 'https://example.test/fixture-org/repo/pull/734',
          kind: 'github_pull_request',
          reference: 'https://example.test/fixture-org/repo/pull/734',
          title: 'Update the fictional retry policy',
          url: 'https://example.test/fixture-org/repo/pull/734',
          state: 'failed',
        },
      ],
      occurredAt: '2026-06-01T12:00:00Z',
      reason: 'The fictional pull request was closed.',
    },
  }
  const regularSession: Session = {
    ...failedSession,
    id: 'fixture-regular-session',
    title: 'Review the fictional retry policy',
    untilDoneNeedsAction: false,
  }
  const renderRows = (selected: Session | null) => {
    const selectedItem =
      selected === null ? undefined : sessionInboxItems(selected)[0]
    act(() => {
      root?.render(
        <InboxView
          {...baseInboxProps}
          sessions={[failedSession, regularSession]}
          selectedId={selected?.id ?? null}
          selectedGroupId={selectedItem?.key ?? null}
        />,
      )
    })
  }
  const rowForTitle = (title: string) => {
    const row = Array.from(
      container.querySelectorAll<HTMLElement>(
        '.inbox-item-group [data-session-row]',
      ),
    ).find(
      (candidate) =>
        candidate.querySelector('.inbox-item-title')?.textContent === title,
    )
    if (row === undefined) throw new Error(`The ${title} row was not rendered`)
    return row
  }

  renderRows(failedSession)
  const selectedFailedBackground = getComputedStyle(
    rowForTitle(failedSession.title),
  ).backgroundColor
  renderRows(regularSession)
  const selectedRegularBackground = getComputedStyle(
    rowForTitle(regularSession.title),
  ).backgroundColor

  renderRows(null)
  const failedRow = rowForTitle(failedSession.title)
  await act(async () => {
    await userEvent.hover(failedRow)
  })
  const hoveredFailedBackground = getComputedStyle(failedRow).backgroundColor
  const regularRow = rowForTitle(regularSession.title)
  await act(async () => {
    await userEvent.hover(regularRow)
  })
  const hoveredRegularBackground = getComputedStyle(regularRow).backgroundColor

  const snapshot = () => ({
    selectedBackgroundsMatch:
      selectedFailedBackground === selectedRegularBackground,
    hoverBackgroundsMatch: hoveredFailedBackground === hoveredRegularBackground,
  })

  expect(snapshot()).toEqual({
    selectedBackgroundsMatch: true,
    hoverBackgroundsMatch: true,
  })
})
