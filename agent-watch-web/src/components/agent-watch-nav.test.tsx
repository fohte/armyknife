import '#index.css'

import { act, type ComponentProps, useEffect, useState } from 'react'
import { createRoot, type Root } from 'react-dom/client'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import { page, userEvent } from 'vitest/browser'

import {
  AsyncActionFeedbackProvider,
  useAsyncActionStarter,
} from '#async-action-feedback'
import { AgentWatchNav } from '#components/agent-watch-nav'
import { MobileNavDrawer } from '#components/mobile-nav-drawer'
import {
  createSessionElapsedStore,
  SessionElapsedStoreProvider,
} from '#components/session-elapsed-context'
import type { Session } from '#types'
import { useNavFolds } from '#use-nav-folds'

let container: HTMLDivElement
let root: Root | null = null
let titleBarFixture: HTMLDivElement | null = null

const baseTodaySession: Session = {
  id: 'today-session',
  engine: 'claude',
  workType: 'development',
  workTypeDisplay: { icon: 'code', color: null },
  category: 'needs_action',
  isPaused: false,
  kind: 'Question',
  title: 'Review the retry policy',
  preview: null,
  elapsedSeconds: 0,
  unread: false,
  task: null,
  repo: 'sample/repository',
  project: 'sample project',
  parent: null,
  ancestorSessionIds: [],
  pullRequest: null,
}

type NavOverrides = Partial<
  Omit<ComponentProps<typeof AgentWatchNav>, 'folds'>
> & { loaded?: boolean }

function Nav({
  sessions = [],
  openSession,
  loaded = true,
  ...overrides
}: NavOverrides) {
  const folds = useNavFolds(sessions, openSession?.id, loaded)

  return (
    <AgentWatchNav
      activeView="inbox"
      paletteShortcut={{
        modifier: 'ctrlKey',
        label: 'Ctrl K',
        ariaLabel: 'Control K',
      }}
      needsActionCount={0}
      onViewChange={() => undefined}
      onSelectSession={() => undefined}
      onOpenPalette={() => undefined}
      {...overrides}
      sessions={sessions}
      openSession={openSession}
      folds={folds}
    />
  )
}

function renderNav(overrides: NavOverrides = {}) {
  root = createRoot(container)
  act(() => {
    root?.render(<Nav {...overrides} />)
  })
}

function click(selector: string) {
  const button = container.querySelector<HTMLButtonElement>(selector)
  if (button === null) throw new Error(`Button not found: ${selector}`)
  act(() => {
    button.click()
  })
}

function readRows(section: string) {
  return Array.from(
    container.querySelectorAll<HTMLElement>(`${section} .nav-row`),
    (row) => row.textContent,
  )
}

function familySessions(): Session[] {
  return [
    { ...baseTodaySession, id: 'parent', title: 'Parent', isToday: true },
    {
      ...baseTodaySession,
      id: 'child',
      title: 'Child',
      ancestorSessionIds: ['parent'],
    },
  ]
}

function StartFailedAction() {
  const start = useAsyncActionStarter(() => undefined)

  useEffect(() => {
    start({
      kind: 'merge',
      sessionId: 'fixture-session',
      sessionTitle: 'Fixture session',
      run: () =>
        Promise.resolve({ status: 'mergeFailed', error: 'Fixture failure' }),
    })
  }, [start])

  return null
}

function MobileNavigationWithActivity({
  onCloseNavigation,
}: {
  onCloseNavigation: () => void
}) {
  const [open, setOpen] = useState(true)
  const closeNavigation = () => {
    onCloseNavigation()
    setOpen(false)
  }

  return (
    <MobileNavDrawer open={open} onClose={closeNavigation}>
      <Nav isMobile onCloseNavigation={closeNavigation} />
    </MobileNavDrawer>
  )
}

beforeEach(() => {
  window.localStorage.removeItem('agent-watch-web:nav-folds')
  vi.stubGlobal('IS_REACT_ACT_ENVIRONMENT', true)
  document.documentElement.removeAttribute('data-agent-watch-desktop')
  titleBarFixture = null
  container = document.createElement('div')
  container.className = 'agent-watch-shell'
  document.body.append(container)
})

afterEach(() => {
  if (root !== null) act(() => root?.unmount())
  root = null
  container.remove()
  titleBarFixture?.remove()
  titleBarFixture = null
  document.documentElement.removeAttribute('data-agent-watch-desktop')
  vi.useRealTimers()
  vi.restoreAllMocks()
  vi.unstubAllGlobals()
})

it('drags desktop headers while preserving browser and mobile header regions', () => {
  titleBarFixture = document.createElement('div')
  const fixture = titleBarFixture
  fixture.innerHTML = `
    <section class="inbox-view">
      <header class="view-header"><button>Close</button></header>
    </section>
    <section class="conversation-pane">
      <header class="conversation-header"><a href="#session">Session</a></header>
    </section>
    <section class="conversation-pane" data-mobile="true">
      <header class="conversation-header"><a href="#mobile-session">Mobile session</a></header>
    </section>
  `
  document.body.append(fixture)
  renderNav()

  const brandRow = container.querySelector<HTMLElement>('.brand-row')
  const brandButton =
    container.querySelector<HTMLButtonElement>('.brand-row button')
  const inboxHeader = fixture.querySelector<HTMLElement>('.view-header')
  const inboxButton = fixture.querySelector<HTMLButtonElement>('button')
  const conversationHeader = fixture.querySelector<HTMLElement>(
    '.conversation-header',
  )
  const conversationLink = fixture.querySelector<HTMLAnchorElement>('a')
  const mobileConversationHeader = fixture.querySelector<HTMLElement>(
    '.conversation-pane[data-mobile="true"] .conversation-header',
  )
  const mobileConversationLink = fixture.querySelector<HTMLAnchorElement>(
    '.conversation-pane[data-mobile="true"] a',
  )
  const navigation = container.querySelector<HTMLElement>('.agent-watch-nav')
  const navigationScroll = container.querySelector<HTMLElement>(
    '.agent-watch-nav-scroll',
  )
  if (
    brandRow === null ||
    brandButton === null ||
    inboxHeader === null ||
    inboxButton === null ||
    conversationHeader === null ||
    conversationLink === null ||
    mobileConversationHeader === null ||
    mobileConversationLink === null ||
    navigation === null ||
    navigationScroll === null
  ) {
    throw new Error('Title-bar header fixture is incomplete')
  }

  navigation.style.height = '120px'
  navigationScroll.style.height = '80px'
  navigationScroll.style.maxHeight = '80px'
  navigationScroll.style.flex = 'none'
  const scrollFiller = document.createElement('div')
  scrollFiller.style.height = '320px'
  navigationScroll.append(scrollFiller)

  const region = (element: Element) =>
    getComputedStyle(element).getPropertyValue('-webkit-app-region')
  const measureRowScrollOffset = () => {
    const initialTop = brandRow.getBoundingClientRect().top
    navigationScroll.scrollTop = 64
    const scrollOffset = Math.round(
      brandRow.getBoundingClientRect().top - initialTop,
    )
    navigationScroll.scrollTop = 0
    return scrollOffset
  }
  const browserScrollOffset = measureRowScrollOffset()
  const snapshot = () => ({
    browserPadding: getComputedStyle(brandRow).paddingLeft,
    browserPosition: getComputedStyle(brandRow).position,
    browserScrollOffset,
    browserRegions: [
      region(brandRow),
      region(brandButton),
      region(inboxHeader),
      region(inboxButton),
      region(conversationHeader),
      region(conversationLink),
      region(mobileConversationHeader),
      region(mobileConversationLink),
    ],
  })
  const desktopScrollOffset = () => measureRowScrollOffset()
  const desktopSnapshot = () => ({
    desktopPadding: getComputedStyle(brandRow).paddingLeft,
    desktopPosition: getComputedStyle(brandRow).position,
    desktopScrollOffset: desktopScrollOffset(),
    desktopRegions: [
      region(brandRow),
      region(brandButton),
      region(inboxHeader),
      region(inboxButton),
      region(conversationHeader),
      region(conversationLink),
      region(mobileConversationHeader),
      region(mobileConversationLink),
    ],
  })

  expect(snapshot()).toEqual({
    browserPadding: '14px',
    browserPosition: 'static',
    browserScrollOffset: 0,
    browserRegions: [
      'none',
      'none',
      'none',
      'none',
      'none',
      'none',
      'none',
      'none',
    ],
  })

  document.documentElement.dataset['agentWatchDesktop'] = 'true'
  expect(desktopSnapshot()).toEqual({
    desktopPadding: '72px',
    desktopPosition: 'static',
    desktopScrollOffset: 0,
    desktopRegions: [
      'drag',
      'no-drag',
      'drag',
      'no-drag',
      'drag',
      'no-drag',
      'none',
      'none',
    ],
  })
})

it('opens a new session from the desktop navigation', async () => {
  const onNewSession = vi.fn()
  renderNav({ onNewSession })
  const newSessionButton = container.querySelector<HTMLButtonElement>(
    '[aria-label="New session"]',
  )
  if (newSessionButton === null)
    throw new Error('New session button is missing')

  await act(async () => {
    await userEvent.click(newSessionButton)
  })

  expect(onNewSession.mock.calls).toEqual([[]])
})

it('places the new-session action before the palette shortcut with the designed style', () => {
  renderNav()

  const newSessionButton = container.querySelector<HTMLButtonElement>(
    '.brand-row [aria-label="New session"]',
  )
  const paletteButton = container.querySelector<HTMLButtonElement>(
    '.brand-row .agent-watch-command-key',
  )
  const plusIcon = newSessionButton?.querySelector('svg')
  if (
    newSessionButton === null ||
    paletteButton === null ||
    plusIcon === null ||
    plusIcon === undefined
  ) {
    throw new Error('The new-session button and icon are missing')
  }

  const snapshot = () => ({
    actions: Array.from(
      container.querySelectorAll<HTMLButtonElement>('.brand-row button'),
      (button) => button.getAttribute('aria-label'),
    ),
    plusColor: getComputedStyle(newSessionButton).color,
    plusSize: getComputedStyle(plusIcon).width,
    newSessionMarginLeft:
      Number.parseFloat(getComputedStyle(newSessionButton).marginLeft) > 0
        ? 'auto'
        : '0px',
    paletteMarginLeft:
      Number.parseFloat(getComputedStyle(paletteButton).marginLeft) > 0
        ? 'auto'
        : '0px',
  })

  expect(snapshot()).toEqual({
    actions: ['New session', 'Jump to with Control K', 'Hide Inbox'],
    plusColor: 'rgb(212, 212, 216)',
    plusSize: '15px',
    newSessionMarginLeft: 'auto',
    paletteMarginLeft: '0px',
  })
})

it.each([
  {
    platform: 'macOS',
    paletteShortcut: {
      modifier: 'metaKey',
      label: '⌘K',
      ariaLabel: 'Command K',
    },
    label: '⌘K',
    ariaLabel: 'Jump to with Command K',
  },
  {
    platform: 'other platforms',
    paletteShortcut: {
      modifier: 'ctrlKey',
      label: 'Ctrl K',
      ariaLabel: 'Control K',
    },
    label: 'Ctrl K',
    ariaLabel: 'Jump to with Control K',
  },
] as const)(
  'shows the $label shortcut on $platform',
  ({ paletteShortcut, label, ariaLabel }) => {
    renderNav({ paletteShortcut })

    const shortcut = container.querySelector<HTMLButtonElement>(
      '.agent-watch-command-key',
    )
    const snapshot = () => ({
      label: shortcut?.textContent,
      ariaLabel: shortcut?.getAttribute('aria-label'),
    })
    expect(snapshot()).toEqual({ label, ariaLabel })
  },
)

it('opens the command palette when its search icon is clicked', () => {
  let paletteOpened = false
  renderNav({
    onOpenPalette: () => {
      paletteOpened = true
    },
  })

  const searchIcon = container.querySelector('.agent-watch-command-key svg')
  act(() => {
    searchIcon?.dispatchEvent(new MouseEvent('click', { bubbles: true }))
  })

  expect(paletteOpened).toBe(true)
})

it('toggles the Inbox from the navigation and marks the collapsed state', () => {
  const onToggleInbox = vi.fn<() => void>()
  renderNav({ inboxCollapsed: true, onToggleInbox })
  act(() => {
    container
      .querySelector<HTMLButtonElement>('[aria-label="Show Inbox"]')
      ?.click()
  })

  const snapshot = () => ({
    pressed: container
      .querySelector<HTMLButtonElement>('[aria-label="Show Inbox"]')
      ?.getAttribute('aria-pressed'),
    calls: onToggleInbox.mock.calls,
  })
  expect(snapshot()).toEqual({ pressed: 'true', calls: [[]] })
})

it('shows the failed Activity entry above quota in the mobile navigation', () => {
  renderNav({
    isMobile: true,
    activityCount: 2,
    activityFailed: true,
  })

  const activityButton = container.querySelector<HTMLButtonElement>(
    '.async-action-activity-button',
  )
  const activityEntry = container.querySelector<HTMLElement>(
    '.agent-watch-nav-activity',
  )
  const nav = container.querySelector('nav')
  if (activityButton === null || activityEntry === null || nav === null) {
    throw new Error('Mobile navigation Activity state is missing')
  }

  const snapshot = () => ({
    activityLabel: activityButton.getAttribute('aria-label'),
    searchIconVisible: container.querySelector('.agent-watch-command') !== null,
    navigationFooter: Array.from(nav.children, (element) => element.className),
    activityButtonClass: activityButton.className,
    activityEntryMargin: getComputedStyle(activityEntry).margin,
  })
  expect(snapshot()).toEqual({
    activityLabel: 'Activity, failed actions',
    searchIconVisible: false,
    navigationFooter: [
      'brand-row',
      'view-switch',
      'agent-watch-nav-scroll',
      'agent-watch-nav-footer',
    ],
    activityButtonClass: 'async-action-activity-button is-drawer',
    activityEntryMargin: '8px 0px 4px',
  })
})

it('fills the phone drawer and pins Activity and quota below its scroll list', async () => {
  await page.viewport(390, 844)
  container.style.display = 'flex'
  container.style.width = '320px'
  container.style.height = '844px'
  container.style.overflow = 'hidden'
  renderNav({
    isMobile: true,
    sessions: Array.from({ length: 24 }, (_, index) => ({
      ...baseTodaySession,
      isToday: true,
      id: `starred-${String(index)}`,
      title: `Starred session ${String(index)}`,
    })),
    activityCount: 3,
  })

  const nav = container.querySelector<HTMLElement>('.agent-watch-nav')
  const scroll = container.querySelector<HTMLElement>('.agent-watch-nav-scroll')
  const activity = container.querySelector<HTMLElement>(
    '.agent-watch-nav-activity',
  )
  const quota = container.querySelector<HTMLElement>('.quota-panel')
  if (nav === null || scroll === null || activity === null || quota === null) {
    throw new Error('The phone drawer footer is missing')
  }

  const snapshot = () => {
    const navRect = nav.getBoundingClientRect()
    const scrollRect = scroll.getBoundingClientRect()
    const activityRect = activity.getBoundingClientRect()
    const quotaRect = quota.getBoundingClientRect()
    return {
      navHeight: navRect.height,
      scrollHasOverflow: scroll.scrollHeight > scroll.clientHeight,
      scrollToActivityGap: activityRect.top - scrollRect.bottom,
      activityToQuotaGap: quotaRect.top - activityRect.bottom,
      quotaBottomGap: navRect.bottom - quotaRect.bottom,
    }
  }

  expect(snapshot()).toEqual({
    navHeight: 844,
    scrollHasOverflow: true,
    scrollToActivityGap: 8,
    activityToQuotaGap: 4,
    quotaBottomGap: 0,
  })
})

it('opens desktop Activity beside its row below the navigation list', async () => {
  await page.viewport(1440, 900)
  container.style.display = 'flex'
  container.style.width = '240px'
  container.style.height = '900px'
  container.style.overflow = 'hidden'
  root = createRoot(container)
  await act(async () => {
    root?.render(
      <AsyncActionFeedbackProvider>
        <Nav
          paletteShortcut={{
            modifier: 'metaKey',
            label: '⌘K',
            ariaLabel: 'Command K',
          }}
        />
      </AsyncActionFeedbackProvider>,
    )
    return Promise.resolve()
  })

  const nav = container.querySelector<HTMLElement>('.agent-watch-nav')
  const scroll = container.querySelector<HTMLElement>('.agent-watch-nav-scroll')
  const activity = container.querySelector<HTMLElement>(
    '.agent-watch-nav-activity',
  )
  const activityButton = container.querySelector<HTMLButtonElement>(
    '.async-action-activity-button',
  )
  const quota = container.querySelector<HTMLElement>('.quota-panel')
  if (
    nav === null ||
    scroll === null ||
    activity === null ||
    activityButton === null ||
    quota === null
  ) {
    throw new Error('Desktop navigation Activity is missing')
  }

  quota.style.height = '200px'
  const anchor = activityButton.getBoundingClientRect()
  await act(async () => {
    await userEvent.click(activityButton)
  })

  const dialog = container.querySelector<HTMLElement>('.async-action-activity')
  const backdrop = container.querySelector<HTMLElement>(
    '.async-action-activity-backdrop',
  )
  if (dialog === null || backdrop === null) {
    throw new Error('The desktop Activity dialog is missing')
  }

  const snapshot = () => {
    const navRect = nav.getBoundingClientRect()
    const scrollRect = scroll.getBoundingClientRect()
    const activityRect = activity.getBoundingClientRect()
    const dialogRect = dialog.getBoundingClientRect()
    const quotaRect = quota.getBoundingClientRect()
    return {
      navigationFooter: Array.from(
        nav.children,
        (element) => element.className,
      ),
      activityButtonClass: activityButton.className,
      scrollToActivityGap: activityRect.top - scrollRect.bottom,
      activityToQuotaGap: quotaRect.top - activityRect.bottom,
      quotaBottomGap: navRect.bottom - quotaRect.bottom,
      dialogLeftGap: dialogRect.left - anchor.right,
      dialogToActivityBottomGap: dialogRect.bottom - anchor.bottom,
      backdropColor: getComputedStyle(backdrop).backgroundColor,
    }
  }
  expect(snapshot()).toEqual({
    navigationFooter: [
      'brand-row',
      'view-switch',
      'agent-watch-nav-scroll',
      'agent-watch-nav-footer',
    ],
    activityButtonClass: 'async-action-activity-button is-empty is-open',
    scrollToActivityGap: 8,
    activityToQuotaGap: 8,
    quotaBottomGap: 0,
    dialogLeftGap: 16,
    dialogToActivityBottomGap: 0,
    backdropColor: 'rgba(0, 0, 0, 0)',
  })
})

it('opens a failed action from the phone navigation as a sheet', async () => {
  await page.viewport(390, 844)
  const onCloseNavigation = vi.fn()
  root = createRoot(container)
  await act(() => {
    root?.render(
      <AsyncActionFeedbackProvider>
        <StartFailedAction />
        <MobileNavigationWithActivity onCloseNavigation={onCloseNavigation} />
      </AsyncActionFeedbackProvider>,
    )
    return Promise.resolve()
  })

  const activityButton = container.querySelector<HTMLButtonElement>(
    '.async-action-activity-button',
  )
  expect(activityButton?.getAttribute('aria-label')).toEqual(
    'Activity, failed actions',
  )

  if (activityButton === null) {
    throw new Error('The Activity button is missing')
  }
  await act(async () => {
    await userEvent.click(activityButton)
  })

  const openSnapshot = () => ({
    closeNavigationCalls: onCloseNavigation.mock.calls,
    activityDialogVisible:
      container.querySelector('[role="dialog"][aria-label="Activity"]') !==
      null,
    navigationDialogOpen:
      container.querySelector<HTMLDialogElement>('.mobile-nav-drawer')?.open ??
      false,
  })
  expect(openSnapshot()).toEqual({
    closeNavigationCalls: [[]],
    activityDialogVisible: true,
    navigationDialogOpen: false,
  })

  const activityDialog = container.querySelector<HTMLElement>(
    '.async-action-activity',
  )
  const backdrop = container.querySelector<HTMLElement>(
    '.async-action-activity-backdrop',
  )
  if (activityDialog === null || backdrop === null) {
    throw new Error('The phone Activity sheet is missing')
  }

  const sheetSnapshot = () => ({
    dialogClass: activityDialog.className,
    dialogPosition: getComputedStyle(activityDialog).position,
    dialogWidth: activityDialog.getBoundingClientRect().width,
    dialogBottomGap:
      window.innerHeight - activityDialog.getBoundingClientRect().bottom,
    backdropClass: backdrop.className,
    backdropColor: getComputedStyle(backdrop).backgroundColor,
  })
  expect(sheetSnapshot()).toEqual({
    dialogClass: 'async-action-activity is-anchored',
    dialogPosition: 'static',
    dialogWidth: 390,
    dialogBottomGap: 0,
    backdropClass: 'async-action-activity-backdrop is-anchored',
    backdropColor: 'rgba(0, 0, 0, 0.55)',
  })
})

it('opens Activity as a sheet throughout the mobile layout breakpoint', async () => {
  await page.viewport(710, 844)
  const onCloseNavigation = vi.fn()
  root = createRoot(container)
  await act(() => {
    root?.render(
      <AsyncActionFeedbackProvider>
        <MobileNavigationWithActivity onCloseNavigation={onCloseNavigation} />
      </AsyncActionFeedbackProvider>,
    )
    return Promise.resolve()
  })

  const activityButton = container.querySelector<HTMLButtonElement>(
    '.async-action-activity-button',
  )
  if (activityButton === null) {
    throw new Error('The Activity button is missing')
  }
  await act(async () => {
    await userEvent.click(activityButton)
  })

  const dialog = container.querySelector<HTMLElement>('.async-action-activity')
  const backdrop = container.querySelector<HTMLElement>(
    '.async-action-activity-backdrop',
  )
  if (dialog === null || backdrop === null) {
    throw new Error('The Activity sheet is missing')
  }

  const dialogRect = dialog.getBoundingClientRect()
  const snapshot = () => ({
    dialogPosition: getComputedStyle(dialog).position,
    dialogWidth: dialogRect.width,
    dialogRightGap: window.innerWidth - dialogRect.right,
    dialogBottomGap: window.innerHeight - dialogRect.bottom,
    backdropColor: getComputedStyle(backdrop).backgroundColor,
  })
  expect(snapshot()).toEqual({
    dialogPosition: 'static',
    dialogWidth: 710,
    dialogRightGap: 0,
    dialogBottomGap: 0,
    backdropColor: 'rgba(0, 0, 0, 0.55)',
  })
})

it('lists starred sessions and every live session by repository as one-line rows', () => {
  renderNav({ sessions: familySessions() })

  const snapshot = () => ({
    views: Array.from(
      container.querySelectorAll('.view-switch-button'),
      (button) => button.textContent,
    ),
    starred: readRows('.starred-nav'),
    repositories: readRows('.repository-nav'),
  })

  expect(snapshot()).toEqual({
    views: ['Inbox0', 'Board'],
    starred: ['Parent0s'],
    repositories: ['▾repository2', '▾Parent0s', 'Child0s'],
  })
})

it('opens a session from its row and folds its children from the caret', () => {
  const onSelectSession = vi.fn<(id: string) => void>()
  renderNav({ sessions: familySessions(), onSelectSession })

  click('.repository-nav [aria-label="Child sessions of Parent"]')
  const folded = readRows('.repository-nav')
  click('.repository-nav .nav-session-row .nav-row-button')

  const snapshot = () => ({ folded, opened: onSelectSession.mock.calls })

  expect(snapshot()).toEqual({
    folded: ['▾repository2', '▸Parent0s'],
    opened: [['parent']],
  })
})

it('keeps folds across a remount', () => {
  renderNav({ sessions: familySessions() })
  click('.nav-repository-row button')
  act(() => root?.unmount())

  renderNav({ sessions: familySessions() })

  expect(readRows('.repository-nav')).toEqual(['▸repository2'])
})

it('forgets the fold of a session that left the list', () => {
  renderNav({ sessions: familySessions() })
  click('[aria-label="Child sessions of Parent"]')

  act(() => {
    root?.render(<Nav sessions={[]} />)
  })

  expect(window.localStorage.getItem('agent-watch-web:nav-folds')).toEqual(
    '{"repositories":[],"parents":[],"delegates":[]}',
  )
})

function delegateSessions(): Session[] {
  return familySessions().map((session) =>
    session.id === 'child'
      ? { ...session, category: 'in_progress', isDelegate: true }
      : session,
  )
}

it('expands the delegates row and keeps it expanded across a remount', () => {
  // Stored before delegates could be expanded.
  window.localStorage.setItem(
    'agent-watch-web:nav-folds',
    '{"repositories":[],"parents":[]}',
  )
  renderNav({ sessions: delegateSessions() })
  const delegates = () => ({
    rows: readRows('.repository-nav'),
    expanded: container
      .querySelector('.nav-more-row button')
      ?.getAttribute('aria-expanded'),
  })
  const before = delegates()
  click('.nav-more-row button')
  act(() => root?.unmount())

  renderNav({ sessions: delegateSessions() })
  const after = delegates()
  click('.nav-more-row button')

  const snapshot = () => ({ before, after, pressedAgain: delegates() })
  const folded = {
    rows: ['▾repository1', '▾Parent0s', '▸1 delegate'],
    expanded: 'false',
  }
  expect(snapshot()).toEqual({
    before: folded,
    after: {
      rows: ['▾repository1', '▾Parent0s', '▾1 delegate', 'Child0s'],
      expanded: 'true',
    },
    pressedAgain: folded,
  })
})

it('counts several delegates in the plural', () => {
  renderNav({
    sessions: [
      ...delegateSessions(),
      {
        ...baseTodaySession,
        id: 'other-child',
        title: 'Other child',
        category: 'in_progress',
        ancestorSessionIds: ['parent'],
        isDelegate: true,
      },
    ],
  })

  expect(readRows('.repository-nav')).toEqual([
    '▾repository1',
    '▾Parent0s',
    '▸2 delegates',
  ])
})

it('forgets the expanded delegates of a session that left the list', () => {
  renderNav({ sessions: delegateSessions() })
  click('.nav-more-row button')

  act(() => {
    root?.render(<Nav sessions={[]} />)
  })

  expect(window.localStorage.getItem('agent-watch-web:nav-folds')).toEqual(
    '{"repositories":[],"parents":[],"delegates":[]}',
  )
})

it('still folds when storage is unavailable', () => {
  vi.spyOn(Storage.prototype, 'getItem').mockImplementation(() => {
    throw new Error('storage unavailable')
  })
  vi.spyOn(Storage.prototype, 'setItem').mockImplementation(() => {
    throw new Error('storage unavailable')
  })
  renderNav({ sessions: familySessions() })

  click('.nav-repository-row button')

  expect(readRows('.repository-nav')).toEqual(['▸repository2'])
})

it('shades the open session in both Starred and its repository', () => {
  const sessions = familySessions()
  renderNav({ sessions, openSession: sessions[0] })

  const snapshot = () =>
    Array.from(
      container.querySelectorAll<HTMLElement>('.nav-session-row'),
      (row) => ({
        title: row.querySelector('.nav-row-title')?.textContent,
        background: getComputedStyle(row).backgroundColor,
      }),
    )

  expect(snapshot()).toEqual([
    { title: 'Parent', background: 'rgb(38, 38, 38)' },
    { title: 'Parent', background: 'rgb(38, 38, 38)' },
    { title: 'Child', background: 'rgba(0, 0, 0, 0)' },
  ])
})

it('opens the session from the space before a row without children', () => {
  const onSelectSession = vi.fn<(id: string) => void>()
  renderNav({ sessions: [baseTodaySession], onSelectSession })

  click('.repository-nav .nav-session-row .nav-row-caret[aria-hidden="true"]')

  expect(onSelectSession.mock.calls).toEqual([['today-session']])
})

it('indents repository rows by level and lines up rows without children', () => {
  const idle = 3 * 24 * 60 * 60
  const child = { ancestorSessionIds: ['parent'] }
  renderNav({
    sessions: [
      { ...baseTodaySession, id: 'parent', title: 'Parent' },
      { ...baseTodaySession, ...child, id: 'child', title: 'Child' },
      {
        ...baseTodaySession,
        ...child,
        id: 'idle-child',
        title: 'Idle child',
        elapsedSeconds: idle,
      },
      { ...baseTodaySession, id: 'solo', title: 'Solo', isToday: true },
      {
        ...baseTodaySession,
        id: 'idle',
        title: 'Idle',
        elapsedSeconds: idle,
      },
    ],
  })
  const headingLeft =
    container
      .querySelector('.nav-repository-row .nav-row-caret')
      ?.getBoundingClientRect().left ?? 0
  const offset = (element: Element | null) =>
    element === null || element.getClientRects().length === 0
      ? null
      : element.getBoundingClientRect().left - headingLeft
  const rows = Array.from(container.querySelectorAll('.nav-row'), (row) => ({
    text: row.textContent,
    caret: offset(row.querySelector('button > span')),
    status: offset(row.querySelector('.session-row-status')),
  }))

  expect(rows).toEqual([
    { text: 'Solo0s', caret: null, status: 0 },
    { text: '▾repository5', caret: 0, status: null },
    { text: '▾Parent0s', caret: 12, status: 30 },
    { text: 'Child0s', caret: 26, status: 44 },
    { text: '▸1 more', caret: 26, status: null },
    { text: 'Solo0s', caret: 12, status: 30 },
    { text: '▸1 more', caret: 12, status: null },
  ])
})

it.each([
  { device: 'desktop', isMobile: false },
  { device: 'phone', isMobile: true },
])(
  'lines up Starred status marks with the Inbox and Board icons on $device',
  ({ isMobile }) => {
    const ended: Session = {
      ...baseTodaySession,
      id: 'ended',
      title: 'Ended',
      kind: null,
      isToday: true,
      isEnded: true,
    }
    renderNav({
      sessions: [{ ...baseTodaySession, isToday: true }, ended],
      openSession: ended,
      isMobile,
    })
    const lefts = (selector: string) =>
      Array.from(
        container.querySelectorAll(selector),
        (element) => element.getBoundingClientRect().left,
      )
    const [iconLeft] = lefts('.view-switch-button svg')

    const snapshot = () => ({
      icons: lefts('.view-switch-button svg'),
      starred: lefts('.starred-nav .session-row-status'),
    })
    expect(snapshot()).toEqual({
      icons: [iconLeft, iconLeft],
      starred: [iconLeft, iconLeft],
    })
  },
)

it('keeps the repository heading of the rows in view at the top of the list', () => {
  renderNav({
    sessions: ['garden', 'workshop'].flatMap((repository) =>
      ['1', '2', '3', '4'].map((number) => ({
        ...baseTodaySession,
        id: `${repository}-${number}`,
        title: `${repository} ${number}`,
        repo: `example/${repository}`,
      })),
    ),
  })
  const scroll = container.querySelector<HTMLElement>('.agent-watch-nav-scroll')
  if (scroll === null) throw new Error('The scroll area is missing')
  scroll.style.flex = 'none'
  scroll.style.height = '84px'
  const rows = Array.from(
    container.querySelectorAll<HTMLElement>('.repository-nav .nav-row'),
  )
  const row = (index: number) => {
    const found = rows[index]
    if (found === undefined) throw new Error(`Row not found: ${String(index)}`)
    return found
  }
  const scrollToTop = (index: number) => {
    scroll.scrollTop +=
      row(index).getBoundingClientRect().top -
      scroll.getBoundingClientRect().top
  }
  // What is painted in the first row of the list.
  const atTop = () => {
    const { left, top } = scroll.getBoundingClientRect()
    return document.elementFromPoint(left + 40, top + 14)?.closest('.nav-row')
      ?.textContent
  }

  scrollToTop(2)
  const inGarden = atTop()
  scrollToTop(7)
  const inWorkshop = atTop()
  row(7).querySelector('button')?.focus()
  const focusedRowClearsHeading =
    row(7).getBoundingClientRect().top >= row(5).getBoundingClientRect().bottom

  const snapshot = () => ({
    inGarden,
    inWorkshop,
    headingBackground: getComputedStyle(row(5)).backgroundColor,
    focusedRowClearsHeading,
  })
  expect(snapshot()).toEqual({
    inGarden: '▾garden4',
    inWorkshop: '▾workshop4',
    headingBackground: 'rgb(15, 15, 15)',
    focusedRowClearsHeading: true,
  })
})

it.each([
  { device: 'desktop', isMobile: false, height: '28px', paddingRight: '14px' },
  { device: 'phone', isMobile: true, height: '44px', paddingRight: '16px' },
])(
  'sizes rows for the $device navigation',
  ({ isMobile, height, paddingRight }) => {
    renderNav({ sessions: familySessions(), isMobile })

    const row = container.querySelector<HTMLElement>(
      '.repository-nav .nav-session-row',
    )
    const button = row?.querySelector<HTMLElement>('.nav-row-button')
    if (row === null || button === null || button === undefined) {
      throw new Error('The session row is missing')
    }
    const snapshot = () => ({
      height: getComputedStyle(row).height,
      paddingRight: getComputedStyle(button).paddingRight,
    })

    expect(snapshot()).toEqual({ height, paddingRight })
  },
)

it('keeps a stored parent fold while the list is still loading', () => {
  window.localStorage.setItem(
    'agent-watch-web:nav-folds',
    '{"repositories":[],"parents":["parent"]}',
  )
  renderNav({ sessions: [], loaded: false })

  act(() => {
    root?.render(<Nav sessions={familySessions()} />)
  })

  expect(readRows('.repository-nav')).toEqual(['▾repository2', '▸Parent0s'])
})

it('shows idle sessions from N more and folds them again from Show less', () => {
  renderNav({
    sessions: [
      { ...baseTodaySession, id: 'fresh', title: 'Fresh' },
      {
        ...baseTodaySession,
        id: 'idle',
        title: 'Idle',
        elapsedSeconds: 3 * 24 * 60 * 60,
      },
    ],
  })

  container
    .querySelector<HTMLButtonElement>('.repository-nav .nav-more-row button')
    ?.focus()
  click('.repository-nav .nav-more-row button')
  const expanded = readRows('.repository-nav')
  const expandedFocus = document.activeElement?.textContent
  click('.repository-nav .nav-more-row button')

  const snapshot = () => ({
    expanded,
    expandedFocus,
    folded: readRows('.repository-nav'),
    foldedFocus: document.activeElement?.textContent,
  })
  expect(snapshot()).toEqual({
    expanded: ['▾repository2', 'Fresh0s', 'Idle3d', '▾Show less'],
    expandedFocus: '▾Show less',
    folded: ['▾repository2', 'Fresh0s', '▸1 more'],
    foldedFocus: '▸1 more',
  })
})

it('folds a session into N more once it has been idle for three days', () => {
  vi.useFakeTimers()
  const elapsedStore = createSessionElapsedStore()
  elapsedStore.setStartedAt('idle', Date.now())
  const sessions = [
    {
      ...baseTodaySession,
      id: 'idle',
      title: 'Idle',
      elapsedSeconds: 3 * 24 * 60 * 60 - 1,
    },
  ]
  root = createRoot(container)
  act(() => {
    root?.render(
      <SessionElapsedStoreProvider store={elapsedStore}>
        <Nav sessions={sessions} />
      </SessionElapsedStoreProvider>,
    )
  })
  const before = readRows('.repository-nav')

  act(() => {
    vi.advanceTimersByTime(2_000)
  })

  const snapshot = () => ({ before, after: readRows('.repository-nav') })
  expect(snapshot()).toEqual({
    before: ['▾repository1', 'Idle2d'],
    after: ['▾repository1', '▸1 more'],
  })
})

it('shows the status mark on each navigation row', () => {
  renderNav({
    sessions: [
      {
        ...baseTodaySession,
        id: 'waiting',
        title: 'Waiting session',
        category: 'waiting',
        kind: null,
        isToday: true,
      },
    ],
  })

  const snapshot = () =>
    Array.from(
      container.querySelectorAll('.nav-session-row [role="img"]'),
      (mark) => mark.getAttribute('aria-label'),
    )
  expect(snapshot()).toEqual(['Waiting', 'Waiting'])
})

it('keeps unchanged rows from rendering when the callbacks change', () => {
  let titleReads = 0
  const session = { ...baseTodaySession }
  Object.defineProperty(session, 'title', {
    get() {
      titleReads += 1
      return 'Unchanged'
    },
  })
  renderNav({ sessions: [session] })
  const initialReads = titleReads
  const onSelectSession = vi.fn<(id: string) => void>()

  act(() => {
    root?.render(<Nav sessions={[session]} onSelectSession={onSelectSession} />)
  })
  const rerenderReads = titleReads - initialReads
  click('.nav-session-row .nav-row-button')

  const snapshot = () => ({
    rerenderReads,
    opened: onSelectSession.mock.calls,
  })
  expect(snapshot()).toEqual({
    rerenderReads: 0,
    opened: [['today-session']],
  })
})

it.each([
  { layout: 'desktop', isMobile: false },
  { layout: 'phone', isMobile: true },
])(
  'clears the window buttons in the desktop app at the $layout width',
  ({ isMobile }) => {
    document.documentElement.dataset['agentWatchDesktop'] = 'true'
    renderNav({ isMobile })

    const brandRow = container.querySelector<HTMLElement>('.brand-row')
    if (brandRow === null) throw new Error('The brand row is missing')

    expect(getComputedStyle(brandRow).paddingLeft).toEqual('72px')
  },
)
