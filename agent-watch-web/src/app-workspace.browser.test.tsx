import { ok } from 'neverthrow'
import { act } from 'react'
import { createRoot, type Root } from 'react-dom/client'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'

import { AppWorkspace } from '#app-workspace'
import { getCommandPaletteShortcut } from '#command-palette-shortcut'
import { createNewSessionStoryState } from '#new-session-story-fixtures.test'
import type { Session } from '#types'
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

function WorkspaceProbe({
  sessions,
  closeDoneSessions,
}: {
  sessions: readonly Session[]
  closeDoneSessions: Parameters<
    typeof useAppSessionClose
  >[0]['closeDoneSessions']
}) {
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
    selectedId: null,
    selectedGroupId: null,
    selectedVisibleGroupId: null,
    messageId: null,
    linkedMessageRequestId: 0,
    selectedSession: undefined,
    showMobileConversation: false,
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
    openMessageFromNavigation: noop,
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
    <AppWorkspace
      state={state}
      actions={actions}
      updateNoticeVersion={null}
      savedViews={savedViews}
      newSession={inactiveNewSession}
      paletteShortcut={getCommandPaletteShortcut('MacIntel')}
    />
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
