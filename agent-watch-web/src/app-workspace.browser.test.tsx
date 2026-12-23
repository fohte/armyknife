import { ok } from 'neverthrow'
import { act, useState } from 'react'
import { createRoot, type Root } from 'react-dom/client'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'

import { AppWorkspace } from '#app-workspace'
import { getCommandPaletteShortcut } from '#command-palette-shortcut'
import type { SessionTabReference } from '#components/session-view-tabs'
import { createNewSessionStoryState } from '#new-session-story-fixtures.test'
import { SessionOperationProvider } from '#session-operation-context'
import type { ChatItem, Session, SessionActions } from '#types'
import { useAppSessionClose } from '#use-app-session-close'
import { useLaterSessionActions } from '#use-later-session-actions'

const titleReadsBySessionId = new Map<string, number>()
const emptySessions: readonly Session[] = []
const emptySessionRefreshRevisions = new Map<string, number>()
const laterSubmissionInFlight = { current: false }
const noop = () => undefined
const runSessionOperation: Parameters<
  typeof useAppSessionClose
>[0]['runSessionOperation'] = () => Promise.resolve(ok(undefined))
type AppWorkspaceProps = Parameters<typeof AppWorkspace>[0]

const savedViews: AppWorkspaceProps['savedViews'] = {
  activeSavedViewId: null,
  deleteView: noop,
  saveView: noop,
  saveViewName: '',
  saveViewOpen: false,
  savedViews: [],
  savedViewsForNav: [],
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
}: {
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
    runSessionOperation,
    setError: noop,
    setLaterExpanded: noop,
  })
  const state: AppWorkspaceProps['state'] = {
    isMobile: true,
    view: 'inbox',
    selectedId: selectedSession?.id ?? null,
    selectedGroupId: null,
    selectedVisibleGroupId: null,
    messageId: null,
    linkedMessageRequestId: 0,
    selectedSession,
    showMobileConversation: selectedSession !== undefined,
    newSessionMode: null,
    mobileNavOpen: false,
    inboxCollapsed: false,
    sessions,
    inboxSessions: sessions,
    todaySessions: emptySessions,
    sessionRefreshRevisions: emptySessionRefreshRevisions,
    sessionsReceivedAt: 0,
    loaded: true,
    error: null,
    inboxFilterQuery: '',
    inboxSort: 'priority',
    inboxSortStorageAvailable: true,
    showAllInProgress: true,
    showAllWaiting: true,
    laterExpanded: false,
    collapsedLaterGroupIds: new Set(),
    inProgressExpanded: false,
    waitingExpanded: false,
    doneExpanded: false,
    statusPanelOpen: false,
    activeSessionView: null,
    sessionTabRequest,
    pendingLaunch: null,
    projects: [],
    focusedProjectName: null,
    hideQuietProjects: false,
    workTypeNavGroups: [],
    needsActionCount: sessions.length,
    composerFocusRequest: null,
    laterSession: undefined,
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
    setShowAllInProgress: noop,
    setShowAllWaiting: noop,
    setLaterExpanded: noop,
    setSelectedInboxRow: noop,
    toggleLaterGroup: noop,
    setInProgressExpanded: noop,
    setWaitingExpanded: noop,
    setDoneExpanded: noop,
    setMobileNavOpen: noop,
    setStatusPanelOpen: noop,
    setActiveSessionView: noop,
    setSessionTabRequest,
    onStart: noop,
    setHideQuietProjects: noop,
    setCommandPaletteOpen: noop,
    setFocusedProjectName: noop,
    toggleInbox: noop,
    toggleStatusPanel: noop,
    toggleToday: noop,
    selectInboxSavedView: noop,
    selectSavedViewFromNavigation: noop,
    openSessionFromNavigation: noop,
    openMessageFromNavigation: onMessageNavigation,
    openMobilePalette: noop,
    openNewSession: noop,
    closeNewSession: noop,
    switchFromNewSessionToSession: noop,
    openConversation: noop,
    openTodaySession: noop,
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

afterEach(() => {
  if (root !== null) {
    act(() => root?.unmount())
    root = null
  }
  container.remove()
  titleReadsBySessionId.clear()
  vi.unstubAllGlobals()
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
      container.querySelectorAll<HTMLElement>('.session-title'),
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
          messages: [linkedMessage],
          backgroundTasks: [],
          start: 0,
          total: 1,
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
  const onMessageNavigation =
    vi.fn<(sessionId: string, messageId: string) => void>()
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
