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
import { useMobileLayout, useSessionMobileNavigation } from '#mobile-layout'
import { useSessionHistory } from '#session-history'
import { SessionOperationProvider } from '#session-operation-context'
import type { Session } from '#types'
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
  const [selectedInboxRow, setSelectedInboxRow] = useState<{
    sessionId: string
    groupId: string | null
  } | null>(null)
  const [sessionElapsedStore] = useState(createSessionElapsedStore)
  const {
    pendingOperations,
    optimisticSessions,
    dispatchSessionOperation,
    runSessionOperation,
    recordSessionSnapshot,
  } = useAppSessionOperations(sessions)
  const { nowMs } = useLaterDeadlineClock(optimisticSessions)
  const [workTypeNavLabels, setWorkTypeNavLabels] = useState<
    Record<string, string>
  >({})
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
  const [statusPanelOpen, setStatusPanelOpen] = useState(false)
  const [mobileNavOpen, setMobileNavOpen] = useState(false)
  const [manualInboxCollapsed, setManualInboxCollapsed] = useState<
    boolean | null
  >(null)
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
  const inboxCollapsed = manualInboxCollapsed ?? statusPanelOpen
  const toggleInbox = useCallback(() => {
    setManualInboxCollapsed((manual) => !(manual ?? statusPanelOpen))
  }, [statusPanelOpen])
  const toggleStatusPanel = useCallback(() => {
    setStatusPanelOpen((open) => !open)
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
    workTypeNavGroups,
    needsActionCount,
    inboxSort,
  } = useAppSessionProjection({
    optimisticSessions,
    elapsedStartedAtForSession: sessionElapsedStore.getStartedAt,
    nowMs,
    inboxFilterQuery,
    laterExpanded,
    selectedId,
    setShowAllInProgress,
    setShowAllWaiting,
    workTypeNavLabels,
    view,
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
    pendingFocusSessionId,
    closeDoneSessions,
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

  useAppSessionFeed({
    sessionElapsedStore,
    recordSessionSnapshot,
    recordSessionChanges,
    setWorkTypeNavLabels,
    setSessions,
    setSessionsReceivedAt,
    setLoaded,
    setError,
    setAvailableVersion,
    onUsage,
    onUsageError,
    notifyReviewDocumentsChanged,
  })

  const laterSession = sessionsWithElapsedTime.find(
    (session) => session.id === laterSessionId,
  )
  const selectedSession = sessionsWithElapsedTime.find(
    (session) => session.id === selectedId,
  )
  const selectedRowGroupId =
    selectedInboxRow?.sessionId === selectedId ? selectedInboxRow.groupId : null
  const selectedGroupId =
    inboxSort.navigationRows.find(
      (row) =>
        row.session.id === selectedId && row.groupId === selectedRowGroupId,
    )?.groupId ??
    inboxSort.navigationRows.find((row) => row.session.id === selectedId)
      ?.groupId ??
    null
  const selectInboxSavedView = useCallback(
    (id: string) => {
      const query = savedViews.selectView(id)
      if (query === null) return
      setInboxFilterQuery(query)
      navigate((current) => ({
        ...current,
        view: 'inbox',
        conversationOpen: isMobile ? false : current.conversationOpen,
      }))
    },
    [isMobile, navigate, savedViews.selectView],
  )
  const { showConversation: showMobileConversation } =
    useSessionMobileNavigation({
      isMobile,
      conversationOpen: mobileConversationOpen,
      navigableSessions: inboxSort.navigableSessions,
      selectedId,
      selectedSessionExists: selectedSession !== undefined,
      sessionsLoaded: loaded,
      navigate,
    })
  const closeMobileNav = useCallback(() => {
    setMobileNavOpen(false)
  }, [])
  useEffect(() => {
    if (!isMobile || showMobileConversation) closeMobileNav()
  }, [closeMobileNav, isMobile, showMobileConversation])
  const openMobilePalette = useCallback(() => {
    closeMobileNav()
    setCommandPaletteOpen(true)
  }, [closeMobileNav])
  const openSessionFromNavigation = useCallback(
    (id: string) => {
      closeMobileNav()
      openSessionInInbox(id)
    },
    [closeMobileNav, openSessionInInbox],
  )
  const openMessageFromNavigation = useCallback(
    (sessionId: string, messageId: string) => {
      closeMobileNav()
      openMessageInInbox(sessionId, messageId)
    },
    [closeMobileNav, openMessageInInbox],
  )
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
    toggleStatusPanel,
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
  const selectSavedViewFromNavigation = useCallback(
    (id: string) => {
      closeMobileNav()
      selectInboxSavedView(id)
    },
    [closeMobileNav, selectInboxSavedView],
  )
  return (
    <SessionElapsedStoreProvider store={sessionElapsedStore}>
      <AppWorkspace
        state={{
          isMobile,
          view,
          selectedId,
          selectedGroupId,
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
          statusPanelOpen,
          pendingLaunch,
          projects,
          focusedProjectName,
          hideQuietProjects,
          workTypeNavGroups,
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
          workTypeNavLabels,
          pendingFocusSessionId,
          closeConfirmationSession,
          discardConfirmation,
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
          setStatusPanelOpen,
          setHideQuietProjects,
          setCommandPaletteOpen,
          setFocusedProjectName,
          onStart: startSessionLaunch,
          toggleInbox,
          toggleStatusPanel,
          toggleToday,
          selectInboxSavedView,
          selectSavedViewFromNavigation,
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
          selectSession,
          orderedSessions,
          onBack: backToInbox,
          onComposerFocusRequestHandled: handleComposerFocusRequest,
          focusSession,
          runPaletteCommand,
          navigate,
          clearLinkedMessage,
          closeMobileNav,
          dismissUpdateNotice: setDismissedVersion,
        }}
        savedViews={savedViews}
        newSession={newSession}
        paletteShortcut={getCommandPaletteShortcut(navigator.platform)}
      />
    </SessionElapsedStoreProvider>
  )
}
