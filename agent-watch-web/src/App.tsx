import { useCallback, useEffect, useState } from 'react'

import { AppWorkspace } from '#app-workspace'
import {
  AsyncActionFeedbackProvider,
  useAsyncActionStarter,
} from '#async-action-feedback'
import { useCommandPaletteController } from '#command-palette-controller'
import { getCommandPaletteShortcut } from '#command-palette-shortcut'
import {
  AgentUsageProvider,
  useAgentUsageContext,
} from '#components/agent-usage-context'
import { SessionConversationCacheProvider } from '#components/session-conversation-cache'
import {
  createSessionElapsedStore,
  SessionElapsedStoreProvider,
} from '#components/session-elapsed-context'
import { useMobileLayout } from '#mobile-layout'
import {
  createReferencedItemStores,
  ReferencedItemsContext,
} from '#referenced-items'
import { ReferencedSessionsContext } from '#referenced-sessions'
import { useSessionHistory } from '#session-history'
import { SessionOperationProvider } from '#session-operation-context'
import type { Session } from '#types'
import { useAppNavigationActions } from '#use-app-navigation-actions'
import { useAppSelectedSession } from '#use-app-selected-session'
import { useAppSessionClose } from '#use-app-session-close'
import { useAppSessionFeed } from '#use-app-session-feed'
import { useAppSessionNavigationEffects } from '#use-app-session-navigation-effects'
import { useAppSessionOperations } from '#use-app-session-operations'
import { useAppSessionProjection } from '#use-app-session-projection'
import { useAppWindowEffects } from '#use-app-window-effects'
import { useComposerFocus } from '#use-composer-focus'
import { useLaterDeadlineClock } from '#use-later-deadline-clock'
import { useLaterSessionActions } from '#use-later-session-actions'
import { useNewSession } from '#use-new-session'
import { useNewSessionNavigation } from '#use-new-session-navigation'
import { usePendingMergeRetryNavigation } from '#use-pending-merge-retry-navigation'
import { useSessionLaunch } from '#use-session-launch'
import { useSessionRefreshRevisions } from '#use-session-refresh-revisions'
import { useSessionViewLayout } from '#use-session-view-layout'
import { useWaitPalette } from '#use-wait-palette'

export function App() {
  return (
    <AsyncActionFeedbackProvider>
      <SessionOperationProvider>
        <SessionConversationCacheProvider>
          <AgentUsageProvider>
            <AppContent />
          </AgentUsageProvider>
        </SessionConversationCacheProvider>
      </SessionOperationProvider>
    </AsyncActionFeedbackProvider>
  )
}

function AppContent() {
  const { onUsage, onUsageError } = useAgentUsageContext()

  useAppWindowEffects()

  const {
    isMobile,
    inProgressExpanded,
    setInProgressExpanded,
    waitingExpanded,
    setWaitingExpanded,
    doneExpanded,
    setDoneExpanded,
  } = useMobileLayout()
  const [sessions, setSessions] = useState<Session[]>([])
  const [sessionElapsedStore] = useState(createSessionElapsedStore)
  const [referencedItems] = useState(createReferencedItemStores)
  const {
    pendingOperations,
    optimisticSessions,
    dispatchSessionOperation,
    runSessionOperation,
    recordSessionSnapshot,
  } = useAppSessionOperations(sessions)
  const { nowMs } = useLaterDeadlineClock(optimisticSessions)
  const { sessionRevisions, recordSessionChanges } =
    useSessionRefreshRevisions()
  const notifyReviewDocumentsChanged = useCallback(() => {
    window.dispatchEvent(new Event('review-documents-changed'))
  }, [])
  const [sessionsReceivedAt, setSessionsReceivedAt] = useState(() => Date.now())
  const {
    selectedId,
    messageId,
    linkedMessageRequestId,
    view,
    conversationOpen: mobileConversationOpen,
    newSessionMode,
    backFromNewSession,
    backToInbox,
    clearLinkedMessage,
    navigate,
    navigateToMessage,
    replaceNewSessionWithSession,
  } = useSessionHistory()
  const {
    composerFocusRequest,
    requestComposerFocus,
    handleComposerFocusRequest,
    focusComposer,
  } = useComposerFocus({ isMobile, selectedId })
  const [hideQuietProjects, setHideQuietProjects] = useState(true)
  const [focusedProjectName, setFocusedProjectName] = useState<string | null>(
    null,
  )
  const [inboxFilterQuery, setInboxFilterQuery] = useState('')
  const [sessionInfoOpen, setSessionInfoOpen] = useState(false)
  const {
    activeSessionView,
    setActiveSessionView,
    sessionTabRequest,
    setSessionTabRequest,
    inboxCollapsed,
    toggleInbox,
  } = useSessionViewLayout({
    selectedSessionId: selectedId,
  })
  const [mobileNavOpen, setMobileNavOpen] = useState(false)
  const [showAllInProgress, setShowAllInProgress] = useState(false)
  const [showAllWaiting, setShowAllWaiting] = useState(false)
  const [laterExpanded, setLaterExpanded] = useState(false)
  const [error, setError] = useState<string | null>(null)
  const [availableVersion, setAvailableVersion] = useState<string | null>(null)
  const [dismissedVersion, setDismissedVersion] = useState<string | null>(null)
  const startAsyncAction = useAsyncActionStarter((feedbackError) => {
    setError(feedbackError.message)
  })
  const [loaded, setLoaded] = useState(false)
  const newSession = useNewSession(newSessionMode !== null)
  // A column left open would take the focus when the conversation comes back.
  useEffect(() => {
    setSessionInfoOpen(false)
  }, [view, newSessionMode])
  const toggleSessionInfo = useCallback(() => {
    setSessionInfoOpen((open) => !open)
  }, [])
  const {
    sessionsWithElapsedTime,
    todaySessions,
    inboxSessions,
    orderedSessions,
    collapsedLaterGroupIds,
    toggleLaterGroup,
    savedViews,
    projects,
    needsActionCount,
    inboxSort,
  } = useAppSessionProjection({
    optimisticSessions,
    nowMs,
    inboxFilterQuery,
    laterExpanded,
    selectedId,
    setShowAllInProgress,
    setShowAllWaiting,
    setError,
  })
  const {
    laterSessionId,
    laterTimes,
    laterTimesError,
    laterSubmissionInFlight,
    laterMutationPending,
    waitPaletteSubmissionError,
    waitPaletteOpen,
    openLater,
    closeLater,
    openWaitPalette,
    closeWaitPalette,
    submitLater,
    submitBackNow,
    submitWaitForTargets,
  } = useLaterSessionActions({
    isMobile,
    sessions,
    navigableSessions: inboxSort.navigableSessions,
    pendingOperations,
    navigate,
    runSessionOperation,
    setError,
    setLaterExpanded,
  })
  const {
    isOpen: commandPaletteOpen,
    setIsOpen: setCommandPaletteOpen,
    recentSessionIds,
    runCommand: runPaletteCommand,
    selectSession,
    openConversation,
    openSessionInInbox,
    openMessageInInbox,
    openTodaySession,
    focusSession,
    restartSession,
    pendingFocusSessionId,
    closeDoneSessions,
    restartAllDialogState,
    cancelRestartAllDialog,
    changeRestartAllEngine,
    changeRestartAllUpdateToLatestModel,
    confirmRestartAll,
    toggleToday,
  } = useCommandPaletteController({
    sessions: sessionsWithElapsedTime,
    requestComposerFocus,
    navigate,
    navigateToMessage,
    setError,
    setFocusedProjectName,
    setLaterExpanded,
    selectedId,
    selectedSessionExists:
      selectedId !== null &&
      sessionsWithElapsedTime.some((session) => session.id === selectedId),
    view,
    isMobile,
    conversationOpen: mobileConversationOpen,
    runOperation: runSessionOperation,
    startAsyncAction,
  })
  const waitPalette = useWaitPalette({
    sessionId: waitPaletteOpen ? laterSessionId : null,
    sessions: sessionsWithElapsedTime,
    recentSessionIds,
  })

  const {
    confirmationSession: closeConfirmationSession,
    confirmationChildren: closeConfirmationChildren,
    discardConfirmation,
    requestCloseSession,
    cancelCloseConfirmation,
    confirmCloseSession,
    cancelDiscardConfirmation,
    confirmDiscardChanges,
    closeDoneSession,
  } = useAppSessionClose({
    sessions: sessionsWithElapsedTime,
    runSessionOperation,
    closeDoneSessions,
    openInTerminal: focusSession,
    setError,
  })

  const laterSession = sessionsWithElapsedTime.find(
    (session) => session.id === laterSessionId,
  )
  const {
    selectedSession,
    selectedGroupId,
    selectedVisibleGroupId,
    setSelectedInboxRow,
    showMobileConversation,
    referencedSessions,
  } = useAppSelectedSession({
    sessions: sessionsWithElapsedTime,
    selectedId,
    loaded,
    navigationRows: inboxSort.navigationRows,
    navigableSessions: inboxSort.navigableSessions,
    isMobile,
    view,
    conversationOpen: mobileConversationOpen,
    navigate,
    selectSession,
  })
  const {
    closeMobileNav,
    openMobilePalette,
    openSessionFromNavigation,
    openMessageFromNavigation,
    selectInboxSavedView,
  } = useAppNavigationActions({
    isMobile,
    navigate,
    savedViews,
    setCommandPaletteOpen,
    setInboxFilterQuery,
    setMobileNavOpen,
    openSessionInInbox,
    openMessageInInbox,
  })
  useEffect(() => {
    if (!isMobile || showMobileConversation) closeMobileNav()
  }, [closeMobileNav, isMobile, showMobileConversation])
  useAppSessionFeed({
    sessionElapsedStore,
    recordSessionSnapshot,
    recordSessionChanges,
    setSessions,
    setSessionsReceivedAt,
    setLoaded,
    setError,
    setAvailableVersion,
    onUsage,
    onUsageError,
    notifyReviewDocumentsChanged,
    openSession: openSessionFromNavigation,
  })
  const {
    pendingLaunch,
    start: startSessionLaunch,
    handOff,
  } = useSessionLaunch({
    sessions: sessionsWithElapsedTime,
    newSessionMode,
    view,
    newSession,
    setCommandPaletteOpen,
    openSessionInInbox,
    openSessionFromNavigation,
    navigate,
  })
  const { closeNewSession, openNewSession, switchFromNewSessionToSession } =
    useNewSessionNavigation({
      backFromNewSession,
      closeMobileNav,
      navigate,
      replaceNewSessionWithSession,
      setCommandPaletteOpen,
      handOffSessionLaunch: handOff,
      requestComposerFocus,
    })
  useAppSessionNavigationEffects({
    isMobile,
    navigableSessions: inboxSort.navigableSessions,
    navigationRows: inboxSort.navigationRows,
    navigationAnchorRows: inboxSort.navigationAnchorRows,
    sort: inboxSort.sort,
    inboxFilterQuery,
    inProgressExpanded,
    mobileConversationOpen,
    selectedId,
    selectedGroupId,
    setSelectedInboxRow,
    showAllInProgress,
    showAllWaiting,
    view,
    waitingExpanded,
    setWaitingExpanded,
    selectedSession,
    setLaterExpanded,
    laterSessionId,
    laterSubmissionInFlight,
    closeLater,
    requestCloseSession,
    submitLater,
    openWaitPalette,
    openLater,
    navigate,
    toggleInbox,
    toggleSessionInfo,
    focusComposer,
    newSessionMode,
    openNewSession,
  })
  usePendingMergeRetryNavigation({
    isMobile,
    view,
    selectedId,
    conversationOpen: mobileConversationOpen,
    newSessionMode,
    sessions: sessionsWithElapsedTime,
    openSessionInInbox: openSessionFromNavigation,
  })
  return (
    <SessionElapsedStoreProvider store={sessionElapsedStore}>
      <ReferencedSessionsContext.Provider value={referencedSessions}>
        <ReferencedItemsContext.Provider value={referencedItems}>
          <AppWorkspace
            state={{
              isMobile,
              view,
              selectedId,
              selectedGroupId,
              selectedVisibleGroupId,
              messageId,
              linkedMessageRequestId,
              selectedSession,
              showMobileConversation,
              newSessionMode,
              mobileNavOpen,
              inboxCollapsed,
              sessions: sessionsWithElapsedTime,
              inboxSessions,
              todaySessions,
              sessionRefreshRevisions: sessionRevisions,
              sessionsReceivedAt,
              loaded,
              error,
              inboxFilterQuery,
              inboxSort: inboxSort.sort,
              inboxSortStorageAvailable: inboxSort.storageAvailable,
              showAllInProgress,
              showAllWaiting,
              laterExpanded,
              collapsedLaterGroupIds,
              inProgressExpanded,
              waitingExpanded,
              doneExpanded,
              sessionInfoOpen,
              activeSessionView,
              sessionTabRequest,
              pendingLaunch,
              projects,
              focusedProjectName,
              hideQuietProjects,
              needsActionCount,
              composerFocusRequest,
              laterSession,
              waitPaletteOpen,
              waitPalette,
              waitPaletteSubmissionError,
              laterTimes,
              laterTimesError,
              laterMutationPending,
              commandPaletteOpen,
              recentSessionIds,
              pendingFocusSessionId,
              closeConfirmationSession,
              closeConfirmationChildren,
              discardConfirmation,
              restartAllDialogState,
            }}
            updateNoticeVersion={
              availableVersion === dismissedVersion ? null : availableVersion
            }
            actions={{
              setInboxFilterQuery,
              setInboxSort: inboxSort.setSort,
              setShowAllInProgress,
              setShowAllWaiting,
              setLaterExpanded,
              toggleLaterGroup,
              setInProgressExpanded,
              setWaitingExpanded,
              setDoneExpanded,
              setMobileNavOpen,
              setSessionInfoOpen,
              setActiveSessionView,
              setSessionTabRequest,
              setHideQuietProjects,
              setCommandPaletteOpen,
              setFocusedProjectName,
              onStart: startSessionLaunch,
              toggleInbox,
              toggleSessionInfo,
              toggleToday,
              selectInboxSavedView,
              setSelectedInboxRow,
              openSessionFromNavigation,
              openMessageFromNavigation,
              openMobilePalette,
              openNewSession,
              closeNewSession,
              switchFromNewSessionToSession,
              openConversation,
              openTodaySession,
              openSessionInInbox,
              closeDoneSessions: (doneSessions) => {
                void closeDoneSessions(doneSessions)
              },
              closeDoneSession,
              requestCloseSession,
              cancelCloseConfirmation,
              confirmCloseSession,
              cancelDiscardConfirmation,
              confirmDiscardChanges,
              onLater: openLater,
              closeLater,
              closeWaitPalette,
              laterSubmissionInFlight,
              submitLater,
              submitBackNow,
              openWaitPalette,
              submitWaitForTargets,
              dispatchSessionOperation,
              restartSession,
              selectSession,
              orderedSessions,
              onBack: backToInbox,
              onComposerFocusRequestHandled: handleComposerFocusRequest,
              focusSession,
              runPaletteCommand,
              cancelRestartAllDialog,
              changeRestartAllEngine,
              changeRestartAllUpdateToLatestModel,
              confirmRestartAll,
              navigate,
              clearLinkedMessage,
              closeMobileNav,
              dismissUpdateNotice: setDismissedVersion,
            }}
            savedViews={savedViews}
            newSession={newSession}
            paletteShortcut={getCommandPaletteShortcut(navigator.platform)}
          />
        </ReferencedItemsContext.Provider>
      </ReferencedSessionsContext.Provider>
    </SessionElapsedStoreProvider>
  )
}
