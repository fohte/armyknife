import '#index.css'

import { ok } from 'neverthrow'
import { act, useState } from 'react'
import { createRoot, type Root } from 'react-dom/client'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import { page } from 'vitest/browser'

import { AppWorkspace } from '#app-workspace'
import { getCommandPaletteShortcut } from '#command-palette-shortcut'
import type { SessionTabReference } from '#components/session-view-tabs'
import { NO_TASK_SETUP } from '#components/wait-palette-types'
import { createNewSessionStoryState } from '#new-session-story-fixtures.test'
import { SessionOperationProvider } from '#session-operation-context'
import type { ChatItem, Session, SessionActions } from '#types'
import { useAppSessionClose } from '#use-app-session-close'
import { useLaterSessionActions } from '#use-later-session-actions'

const titleReadsBySessionId = new Map<string, number>()
const emptySessionRefreshRevisions = new Map<string, number>()
const laterSubmissionInFlight = { current: false }
const noop = () => undefined
const runSessionOperation: Parameters<
  typeof useAppSessionClose
>[0]['runSessionOperation'] = () => Promise.resolve(ok(undefined))
type AppWorkspaceProps = Parameters<typeof AppWorkspace>[0]

const savedViews: AppWorkspaceProps['savedViews'] = {
  deleteView: () => true,
  saveView: noop,
  saveViewName: '',
  saveViewOpen: false,
  savedViews: [],
  savedViewSummaries: [],
  selectView: () => null,
  setSaveViewName: noop,
  setSaveViewOpen: noop,
  storageError: null,
}
const inactiveNewSession = createNewSessionStoryState()
const emptyWaitPalette: AppWorkspaceProps['state']['waitPalette'] = {
  sessionTitle: '',
  sessionCategory: 'needs_action',
  sessionTask: null,
  taskSetup: NO_TASK_SETUP,
  linkedSessionCount: 0,
  relatedCandidates: [],
  candidates: [],
  recentCandidates: [],
  selectedCandidates: [],
  query: '',
  isLoading: false,
  error: null,
  setQuery: noop,
  toggleCandidate: noop,
  removeCandidate: noop,
  setCandidateCondition: noop,
}

let container: HTMLDivElement
let root: Root | null = null

beforeEach(() => {
  vi.stubGlobal('IS_REACT_ACT_ENVIRONMENT', true)
})

function makeSession(id: string, title: string): Session {
  const session: Session = {
    id,
    category: 'needs_action',
    isPaused: false,
    kind: 'Question',
    title,
    preview: null,
    elapsedSeconds: 0,
    unread: false,
    task: null,
    repo: 'sample/repository',
    project: 'sample project',
    parent: null,
    ancestorSessionIds: [],
    pullRequest: null,
    workType: 'development',
    waitingItems: [{ kind: 'Question', since: '2030-01-01T10:00:00.000Z' }],
  }
  Object.defineProperty(session, 'title', {
    configurable: true,
    get() {
      titleReadsBySessionId.set(id, (titleReadsBySessionId.get(id) ?? 0) + 1)
      return title
    },
  })
  return session
}

function jsonResponse(body: unknown) {
  return new Response(JSON.stringify(body), {
    headers: { 'Content-Type': 'application/json' },
  })
}

function requestUrl(input: RequestInfo | URL) {
  return typeof input === 'string'
    ? input
    : input instanceof URL
      ? input.href
      : input.url
}

function WorkspaceProbe({
  sessions,
  closeDoneSessions,
  selectedSession,
  onMessageNavigation = noop,
  isMobile = true,
  laterSession,
}: {
  isMobile?: boolean
  laterSession?: Session | undefined
  sessions: readonly Session[]
  closeDoneSessions: Parameters<
    typeof useAppSessionClose
  >[0]['closeDoneSessions']
  selectedSession?: Session
  onMessageNavigation?: (sessionId: string, messageId: string) => void
}) {
  const [sessionTabRequest, setSessionTabRequest] =
    useState<SessionTabReference | null>(null)
  const {
    confirmationSession,
    discardConfirmation,
    closeDoneSession,
    requestCloseSession,
  } = useAppSessionClose({
    sessions,
    runSessionOperation,
    closeDoneSessions,
    openInTerminal: () => Promise.resolve(),
    setError: noop,
  })
  const { openLater } = useLaterSessionActions({
    isMobile: true,
    sessions,
    navigableSessions: sessions,
    pendingOperations: [],
    navigate: noop,
    openSession: noop,
    runSessionOperation,
    setError: noop,
    setLaterExpanded: noop,
  })
  const state: AppWorkspaceProps['state'] = {
    isMobile,
    selectedId: selectedSession?.id ?? null,
    selectedGroupId: null,
    listSelection: {
      selectedId: selectedSession?.id ?? null,
      selectedGroupId: null,
    },
    itemPane: null,
    messageId: null,
    linkedMessageRequestId: 0,
    selectedSession,
    showMobileConversation: selectedSession !== undefined,
    conversationOpen: false,
    newSessionMode: null,
    mobileNavOpen: false,
    sessions,
    inboxSessions: sessions,
    sessionRefreshRevisions: emptySessionRefreshRevisions,
    sessionsReceivedAt: 0,
    sessionsSnapshotRevision: 0,
    loaded: true,
    error: null,
    inboxFilterQuery: '',
    inboxSort: 'priority',
    inboxSortStorageAvailable: true,
    laterExpanded: false,
    collapsedLaterGroupIds: new Set(),
    doneExpanded: false,
    sessionInfoOpen: false,
    sessionTabRequest,
    pendingLaunch: null,
    inboxItemCount: sessions.length,
    composerFocusRequest: null,
    laterSession,
    waitPaletteOpen: false,
    waitPalette: emptyWaitPalette,
    waitPaletteSubmissionError: null,
    laterTimes: null,
    laterTimesError: false,
    laterMutationPending: false,
    commandPaletteOpen: false,
    recentSessionIds: [],
    pendingFocusSessionId: null,
    closeConfirmationSession: confirmationSession,
    closeConfirmationChildren: [],
    discardConfirmation,
    restartAllDialogState: null,
  }
  const actions: AppWorkspaceProps['actions'] = {
    setInboxFilterQuery: noop,
    setInboxSort: noop,
    setLaterExpanded: noop,
    setSelectedInboxRow: noop,
    toggleLaterGroup: noop,
    setDoneExpanded: noop,
    setMobileNavOpen: noop,
    setSessionInfoOpen: noop,
    setSessionTabRequest,
    onStart: noop,
    setCommandPaletteOpen: noop,
    toggleSessionInfo: noop,
    toggleToday: noop,
    selectInboxSavedView: noop,
    openSessionFromNavigation: noop,
    openMessageFromNavigation: onMessageNavigation,
    openMobilePalette: noop,
    openNewSession: noop,
    closeNewSession: noop,
    openConversation: noop,
    openSessionInInbox: noop,
    closeDoneSessions: (closedSessions) => {
      void closeDoneSessions(closedSessions)
    },
    closeDoneSession,
    requestCloseSession,
    cancelCloseConfirmation: noop,
    confirmCloseSession: noop,
    cancelDiscardConfirmation: noop,
    confirmDiscardChanges: noop,
    onLater: openLater,
    closeLater: noop,
    closeWaitPalette: noop,
    laterSubmissionInFlight,
    submitLater: noop,
    submitBackNow: noop,
    openWaitPalette: noop,
    submitWaitForTargets: noop,
    dispatchSessionOperation: noop,
    restartSession: () => Promise.resolve(null),
    selectSession: noop,
    orderedSessions: sessions,
    onBack: noop,
    onComposerFocusRequestHandled: noop,
    focusSession: noop,
    runPaletteCommand: noop,
    cancelRestartAllDialog: noop,
    changeRestartAllEngine: () => Promise.resolve(),
    changeRestartAllUpdateToLatestModel: noop,
    confirmRestartAll: noop,
    navigate: noop,
    clearLinkedMessage: noop,
    closeMobileNav: noop,
    dismissUpdateNotice: noop,
  }

  return (
    <SessionOperationProvider>
      <AppWorkspace
        state={state}
        actions={actions}
        updateNoticeVersion={null}
        savedViews={savedViews}
        newSession={inactiveNewSession}
        paletteShortcut={getCommandPaletteShortcut('MacIntel')}
      />
    </SessionOperationProvider>
  )
}

function dispatchPointer(
  target: Element,
  type: 'pointerdown' | 'pointermove' | 'pointerup',
  clientX: number,
) {
  target.dispatchEvent(
    new PointerEvent(type, {
      bubbles: true,
      button: 0,
      clientX,
      clientY: 0,
      pointerId: 1,
      pointerType: 'touch',
      isPrimary: true,
    }),
  )
}

function stubConversationServer(messages: readonly ChatItem[]) {
  const sessionActions: SessionActions = {
    message: true,
    answerQuestion: true,
    interrupt: false,
    openInTerminal: false,
    rewind: false,
  }
  const fetcher = vi.fn<typeof fetch>((input) => {
    const url = requestUrl(input)
    if (url.endsWith('/messages?limit=100')) {
      return Promise.resolve(
        jsonResponse({
          messages,
          backgroundTasks: [],
          start: 0,
          total: messages.length,
          hasUnansweredProposal: false,
          activeQuestionIndex: null,
        }),
      )
    }
    if (url.endsWith('/actions')) {
      return Promise.resolve(jsonResponse(sessionActions))
    }
    return Promise.resolve(jsonResponse({}))
  })
  vi.stubGlobal(
    'EventSource',
    class {
      static CLOSED = 2
      readyState = 1

      addEventListener() {}

      removeEventListener() {}

      close() {
        this.readyState = 2
      }
    },
  )
  vi.stubGlobal('fetch', fetcher)
  window.localStorage.clear()
}

function clickElement(selector: string, text?: string) {
  const element = Array.from(
    container.querySelectorAll<HTMLElement>(selector),
  ).find((candidate) => text === undefined || candidate.textContent === text)
  if (element === undefined) throw new Error(`Expected ${selector}`)
  act(() => {
    element.click()
  })
}

function requireWebUi() {
  const pane = container.querySelector<HTMLElement>('.web-ui-pane')
  const frame = pane?.querySelector('iframe')
  if (pane == null || frame?.contentDocument == null) {
    throw new Error('Expected the web UI')
  }
  return { pane, frame, document: frame.contentDocument }
}

function screenAroundWebUi() {
  const { pane } = requireWebUi()
  const { innerWidth: width, innerHeight: height } = window
  const points = [1, width / 4, width / 2, width - 2].flatMap((x) =>
    [1, height / 4, height / 2, height - 2].map((y) => [x, y] as const),
  )
  const focusable = Array.from(
    container.querySelectorAll<HTMLElement>(
      'a[href], button, input, select, textarea, [tabindex="0"]',
    ),
  ).filter((element) => !pane.contains(element))
  return {
    webUiCoversScreen: points.every(([x, y]) =>
      pane.contains(document.elementFromPoint(x, y)),
    ),
    restIsReachable: focusable.some((element) => {
      element.focus()
      return document.activeElement === element
    }),
    selectedTab: container.querySelector('[role="tab"][aria-selected="true"]')
      ?.textContent,
  }
}

function openFullScreenWebUi() {
  const session = makeSession('fixture-session', 'Fixture session')
  session.webUis = [{ name: 'Preview', url: 'about:blank' }]
  stubConversationServer([])
  container = document.createElement('div')
  document.body.append(container)
  root = createRoot(container)
  const render = (current: Session = session, laterSession?: Session) => {
    act(() => {
      root?.render(
        <WorkspaceProbe
          isMobile={false}
          sessions={[current]}
          selectedSession={current}
          laterSession={laterSession}
          closeDoneSessions={() => Promise.resolve()}
        />,
      )
    })
  }
  render()
  clickElement('[role="tab"]', 'Preview')
  clickElement('button[aria-label="Full screen"]')
  return { session, render }
}

afterEach(() => {
  if (root !== null) {
    act(() => root?.unmount())
    root = null
  }
  container.remove()
  delete document.documentElement.dataset['agentWatchDesktop']
  titleReadsBySessionId.clear()
  vi.unstubAllGlobals()
})

it('shows an unopened starred reply mark on the phone in the Inbox and conversation', () => {
  const replySession = makeSession('reply-session', 'Reply session')
  replySession.isToday = true
  const openSession = makeSession('open-session', 'Open session')
  stubConversationServer([])
  container = document.createElement('div')
  document.body.append(container)
  root = createRoot(container)

  const render = (selectedSession?: Session) => {
    act(() => {
      root?.render(
        <WorkspaceProbe
          sessions={[replySession, openSession]}
          {...(selectedSession === undefined ? {} : { selectedSession })}
          closeDoneSessions={() => Promise.resolve()}
        />,
      )
    })
  }
  render()
  const inboxButton =
    container.querySelector<HTMLButtonElement>('.mobile-nav-action')
  if (inboxButton === null) throw new Error('Expected the Inbox navigation')
  const inboxLabel = inboxButton.getAttribute('aria-label')

  render(openSession)
  const conversationButton = container.querySelector<HTMLButtonElement>(
    '.mobile-conversation-nav-toggle',
  )
  if (conversationButton === null) {
    throw new Error('Expected the conversation navigation')
  }
  const conversationLabel = conversationButton.getAttribute('aria-label')

  const navigationLabels = () => ({ inboxLabel, conversationLabel })
  expect(navigationLabels()).toEqual({
    inboxLabel: 'Open navigation, a starred session replied',
    conversationLabel: 'Open navigation, a starred session replied',
  })
})

it('does not bold a starred session while its desktop conversation is shown beside the Inbox', () => {
  const shownSession = makeSession('shown-session', 'Shown session')
  shownSession.isToday = true
  stubConversationServer([])
  container = document.createElement('div')
  document.body.append(container)
  root = createRoot(container)

  act(() => {
    root?.render(
      <WorkspaceProbe
        sessions={[shownSession]}
        selectedSession={shownSession}
        isMobile={false}
        closeDoneSessions={() => Promise.resolve()}
      />,
    )
  })

  const starredRows = () =>
    Array.from(
      container.querySelectorAll<HTMLElement>('.starred-nav .nav-session-row'),
      (row) => row.className,
    )
  expect(starredRows()).toEqual(['nav-row nav-session-row'])
})

it('keeps unchanged inbox rows from AppWorkspace from rendering on feed updates', () => {
  container = document.createElement('div')
  document.body.append(container)
  root = createRoot(container)
  const unchangedSession = makeSession('session-unchanged', 'Unchanged title')
  const originalChangedSession = makeSession(
    'session-updated',
    'Original title',
  )
  const initialCloseDoneSessions = vi.fn(() => Promise.resolve())
  const currentCloseDoneSessions = vi.fn(() => Promise.resolve())

  act(() => {
    root?.render(
      <WorkspaceProbe
        sessions={[unchangedSession, originalChangedSession]}
        closeDoneSessions={initialCloseDoneSessions}
      />,
    )
  })
  const unchangedRow =
    container.querySelector<HTMLButtonElement>('[data-session-row]')
  if (unchangedRow === null) throw new Error('Expected an inbox session row')
  // Swiping makes InboxSessionListItem read title, exposing memo regressions.
  act(() => {
    dispatchPointer(unchangedRow, 'pointerdown', 120)
    dispatchPointer(unchangedRow, 'pointermove', 40)
    dispatchPointer(unchangedRow, 'pointerup', 40)
  })
  const unchangedTitleReadsBeforeFeedUpdate =
    titleReadsBySessionId.get(unchangedSession.id) ?? 0
  const updatedSession = makeSession('session-updated', 'Updated title')
  act(() => {
    root?.render(
      <WorkspaceProbe
        sessions={[unchangedSession, updatedSession]}
        closeDoneSessions={currentCloseDoneSessions}
      />,
    )
  })

  const snapshot = () => ({
    unchangedRowRenderedAgain:
      (titleReadsBySessionId.get(unchangedSession.id) ?? 0) !==
      unchangedTitleReadsBeforeFeedUpdate,
    changedRowRendered: (titleReadsBySessionId.get(updatedSession.id) ?? 0) > 0,
    renderedSessionTitles: Array.from(
      container.querySelectorAll<HTMLElement>('.inbox-item-title'),
      (element) => element.textContent,
    ),
  })
  expect(snapshot()).toEqual({
    unchangedRowRenderedAgain: false,
    changedRowRendered: true,
    renderedSessionTitles: ['Unchanged title', 'Updated title'],
  })
})

it('returns to Conversation when a message link is opened from a web UI tab', async () => {
  const session = makeSession('fixture-session', 'Fixture session')
  session.webUis = [{ name: 'Preview', url: 'http://127.0.0.1:49321/' }]
  const linkedMessage: ChatItem = {
    type: 'assistant',
    text: '[Open message](?session=fixture-session&message=fixture-message)',
  }
  stubConversationServer([linkedMessage])
  const onMessageNavigation =
    vi.fn<(sessionId: string, messageId: string) => void>()
  container = document.createElement('div')
  document.body.append(container)
  root = createRoot(container)

  act(() => {
    root?.render(
      <WorkspaceProbe
        sessions={[session]}
        selectedSession={session}
        closeDoneSessions={() => Promise.resolve()}
        onMessageNavigation={onMessageNavigation}
      />,
    )
  })

  await vi.waitFor(() => {
    expect(
      container.querySelector('a[href*="message=fixture-message"]'),
    ).not.toBeNull()
  })
  const previewTab = Array.from(
    container.querySelectorAll<HTMLButtonElement>('[role="tab"]'),
  ).find((tab) => tab.textContent === 'Preview')
  if (previewTab === undefined) throw new Error('Expected the Preview tab')
  act(() => {
    previewTab.click()
  })
  const messageLink = container.querySelector<HTMLAnchorElement>(
    'a[href*="message=fixture-message"]',
  )
  if (messageLink === null) throw new Error('Expected the message link')
  act(() => {
    messageLink.dispatchEvent(
      new MouseEvent('click', { bubbles: true, cancelable: true }),
    )
  })

  await vi.waitFor(() => {
    const conversationTab = container.querySelector<HTMLButtonElement>(
      '[role="tab"][aria-selected="true"]',
    )
    expect(conversationTab?.textContent).toBe('Conversation')
  })
  const snapshot = JSON.stringify({
    selectedTab: container.querySelector<HTMLButtonElement>(
      '[role="tab"][aria-selected="true"]',
    )?.textContent,
    messageNavigations: onMessageNavigation.mock.calls,
  })
  expect(snapshot).toBe(
    '{"selectedTab":"Conversation","messageNavigations":[["fixture-session","fixture-message"]]}',
  )
})

it.each([
  {
    layout: 'desktop',
    isMobile: false,
    width: 1280,
    height: 800,
    button: 32,
    icon: 15,
  },
  {
    layout: 'phone',
    isMobile: true,
    width: 390,
    height: 844,
    button: 44,
    icon: 20,
  },
])(
  'fills the $layout screen with a web UI without reloading it',
  async ({ isMobile, width, height, button, icon }) => {
    await page.viewport(width, height)
    const session = makeSession('fixture-session', 'Fixture session')
    session.webUis = [{ name: 'Preview', url: 'about:blank' }]
    stubConversationServer([])
    container = document.createElement('div')
    document.body.append(container)
    root = createRoot(container)
    act(() => {
      root?.render(
        <WorkspaceProbe
          isMobile={isMobile}
          sessions={[session]}
          selectedSession={session}
          closeDoneSessions={() => Promise.resolve()}
        />,
      )
    })
    clickElement('[role="tab"]', 'Preview')
    const opened = requireWebUi()
    opened.document.body.textContent = 'unsent note'
    const webUiState = () => {
      const current = requireWebUi()
      return {
        controlSizes: ['button', 'button svg'].map((selector) => {
          const box = current.pane
            .querySelector(selector)
            ?.getBoundingClientRect()
          return [box?.width, box?.height]
        }),
        sameFrame: current.frame === opened.frame,
        typed: current.document.body.textContent,
      }
    }

    const enterAndExit = () => {
      clickElement('button[aria-label="Full screen"]')
      act(() => {
        window.dispatchEvent(
          new KeyboardEvent('keydown', { altKey: true, code: 'Digit1' }),
        )
      })
      const fullScreen = { ...screenAroundWebUi(), ...webUiState() }
      clickElement('button[aria-label="Exit full screen"]')
      return { fullScreen, inTab: { ...screenAroundWebUi(), ...webUiState() } }
    }

    expect(enterAndExit()).toEqual({
      fullScreen: {
        webUiCoversScreen: true,
        restIsReachable: false,
        selectedTab: 'Preview',
        sameFrame: true,
        typed: 'unsent note',
        controlSizes: [
          [button, button],
          [icon, icon],
        ],
      },
      inTab: {
        webUiCoversScreen: false,
        restIsReachable: true,
        selectedTab: 'Preview',
        sameFrame: true,
        typed: 'unsent note',
        controlSizes: [
          [button, button],
          [icon, icon],
        ],
      },
    })
  },
)

it('does not restore the full screen when the web UI is registered again', async () => {
  await page.viewport(1280, 800)
  const { session, render } = openFullScreenWebUi()

  const registerAgain = () => {
    render({ ...session, webUis: [] })
    const removed = {
      webUi: container.querySelector('.web-ui-pane') !== null,
      conversationActive: container.querySelector<HTMLElement>(
        '.conversation-pane-body',
      )?.dataset['active'],
    }
    render()
    clickElement('[role="tab"]', 'Preview')
    return { removed, registeredAgain: screenAroundWebUi() }
  }

  expect(registerAgain()).toEqual({
    removed: { webUi: false, conversationActive: 'true' },
    registeredAgain: {
      webUiCoversScreen: false,
      restIsReachable: true,
      selectedTab: 'Preview',
    },
  })
})

it('lets the desktop app move the window by the full screen top row', async () => {
  await page.viewport(1280, 800)
  document.documentElement.dataset['agentWatchDesktop'] = 'true'
  openFullScreenWebUi()

  const topRow = () => {
    const { pane } = requireWebUi()
    const style = (selector: string) => {
      const element = pane.querySelector(selector)
      if (element === null) throw new Error(`Expected ${selector}`)
      return getComputedStyle(element)
    }
    const region = (computed: CSSStyleDeclaration) =>
      computed.getPropertyValue('-webkit-app-region')
    return {
      pane: region(getComputedStyle(pane)),
      header: region(style('.web-ui-pane-header')),
      link: region(style('a')),
      button: region(style('button')),
      // Clear of the window buttons at the top left.
      headerPaddingLeft: style('.web-ui-pane-header').paddingLeft,
    }
  }
  expect(topRow()).toEqual({
    pane: 'no-drag',
    header: 'drag',
    link: 'no-drag',
    button: 'no-drag',
    headerPaddingLeft: '72px',
  })
})

it('shows the Later menu above the full screen web UI', async () => {
  await page.viewport(1280, 800)
  const { session, render } = openFullScreenWebUi()
  render(session, session)

  const topLayerAt = (x: number, y: number) =>
    document
      .elementFromPoint(x, y)
      ?.closest('.later-menu, .later-menu-overlay, .web-ui-pane')?.className
  const laterMenuLayers = () => ({
    center: topLayerAt(640, 400),
    outsideMenu: topLayerAt(1, 1),
  })
  expect(laterMenuLayers()).toEqual({
    center: 'later-menu',
    outsideMenu: 'later-menu-overlay',
  })
})

it('opens the Inbox filter by key only outside the full screen', async () => {
  await page.viewport(1280, 800)
  openFullScreenWebUi()
  const pressSlash = () => {
    act(() => {
      window.dispatchEvent(new KeyboardEvent('keydown', { key: '/' }))
    })
    return container.querySelector('.inbox-filter-dialog') !== null
  }

  const openedByKey = () => {
    const inFullScreen = pressSlash()
    clickElement('button[aria-label="Exit full screen"]')
    return { inFullScreen, inTab: pressSlash() }
  }
  expect(openedByKey()).toEqual({ inFullScreen: false, inTab: true })
})
