import '#index.css'

import { act } from 'react'
import { createRoot, type Root } from 'react-dom/client'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import { userEvent } from 'vitest/browser'

import { InboxView } from '#components/inbox-view'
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
  showAllInProgress: false,
  onShowMore: () => undefined,
  showAllWaiting: false,
  onShowMoreWaiting: () => undefined,
  onSelect: () => undefined,
  laterExpanded: false,
  onToggleLater: () => undefined,
  onToggleToday: () => undefined,
  todaySessions: [],
  onSelectToday: () => undefined,
  isMobile: false,
  inProgressExpanded: false,
  onToggleInProgress: () => undefined,
  waitingExpanded: true,
  onToggleWaiting: () => undefined,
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
    widthMatchesTwelvePixelInsets:
      Math.abs(
        group.getBoundingClientRect().width - (scrollArea.clientWidth - 24),
      ) <= 1,
    overflowsHorizontally: scrollArea.scrollWidth > scrollArea.clientWidth,
  })

  expect(snapshot()).toEqual({
    inset: 12,
    widthMatchesTwelvePixelInsets: true,
    overflowsHorizontally: false,
  })
})

it('uses the regular selected and hover backgrounds for failed wait rows', async () => {
  const failedSession: Session = {
    id: 'fixture-failed-session',
    category: 'needs_action',
    isPaused: false,
    kind: 'Question',
    title: 'Resolve the fictional pull request failure',
    preview: 'Continue after the checks finish.',
    elapsedSeconds: 60,
    unread: false,
    task: null,
    repo: 'fixture-org/repo',
    project: 'fixture project',
    parent: null,
    ancestorSessionIds: [],
    pullRequest: null,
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
  const renderRows = (selectedId: string | null) => {
    act(() => {
      root?.render(
        <InboxView
          {...baseInboxProps}
          sessions={[failedSession, regularSession]}
          selectedId={selectedId}
        />,
      )
    })
  }
  const rowForTitle = (title: string) => {
    const row = Array.from(
      container.querySelectorAll<HTMLElement>(
        '.needs-action-section [data-session-row]',
      ),
    ).find(
      (candidate) =>
        candidate.querySelector('.session-title')?.textContent === title,
    )
    if (row === undefined) throw new Error(`The ${title} row was not rendered`)
    return row
  }

  renderRows(failedSession.id)
  const selectedFailedBackground = getComputedStyle(
    rowForTitle(failedSession.title),
  ).backgroundColor
  renderRows(regularSession.id)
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
