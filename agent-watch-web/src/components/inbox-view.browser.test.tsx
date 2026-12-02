import '#index.css'

import { act } from 'react'
import { createRoot, type Root } from 'react-dom/client'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'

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
