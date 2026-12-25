import { useCallback, useEffect, useRef, useState } from 'react'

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
import { ReviewDocumentStoreProvider } from '#components/review-document-store'
import { SessionConversationCacheProvider } from '#components/session-conversation-cache'
import {
  createSessionElapsedStore,
  SessionElapsedStoreProvider,
} from '#components/session-elapsed-context'
import type { SessionTabReference } from '#components/session-view-tabs'
import { useMobileLayout } from '#mobile-layout'
import {
  createReferencedItemStores,
  ReferencedItemsContext,
} from '#referenced-items'
import { ReferencedSessionsContext } from '#referenced-sessions'
import { isInboxListHidden, useSessionHistory } from '#session-history'
import { SessionOperationProvider } from '#session-operation-context'
import type { Session } from '#types'
import { useAppNavigationActions } from '#use-app-navigation-actions'
import { useAppNewSession } from '#use-app-new-session'
import { useAppSelectedSession } from '#use-app-selected-session'
import { useAppSessionClose } from '#use-app-session-close'
import { useAppSessionFeed } from '#use-app-session-feed'
import { useAppSessionNavigationEffects } from '#use-app-session-navigation-effects'
import { useAppSessionOperations } from '#use-app-session-operations'
import { useAppSessionProjection } from '#use-app-session-projection'
import { useAppWindowEffects } from '#use-app-window-effects'
import { useComposerFocus } from '#use-composer-focus'
import { useInboxItemPane } from '#use-inbox-item-pane'
import { useLaterDeadlineClock } from '#use-later-deadline-clock'
import { useLaterSessionActions } from '#use-later-session-actions'
import { useNewSession } from '#use-new-session'
import { useOpenDraftNavigation } from '#use-open-draft-navigation'
import { usePendingMergeRetryNavigation } from '#use-pending-merge-retry-navigation'
import { useSessionRefreshRevisions } from '#use-session-refresh-revisions'
import { useWaitPalette } from '#use-wait-palette'

export function App() {
  const [referencedItems] = useState(createReferencedItemStores)
  return (
    // Outside the feedback provider, whose toasts and Activity link to items.
    <ReferencedItemsContext.Provider value={referencedItems}>
      <AsyncActionFeedbackProvider>
        <SessionOperationProvider>
          <SessionConversationCacheProvider>
            <ReviewDocumentStoreProvider>
              <AgentUsageProvider>
                <AppContent />
              </AgentUsageProvider>
            </ReviewDocumentStoreProvider>
          </SessionConversationCacheProvider>
        </SessionOperationProvider>
      </AsyncActionFeedbackProvider>
    </ReferencedItemsContext.Provider>
  )
}

function AppContent() {
  const { onUsage, onUsageError } = useAgentUsageContext()

  useAppWindowEffects()

  const { isMobile } = useMobileLayout()
  const [sessions, setSessions] = useState<Session[]>([])
  const [sessionElapsedStore] = useState(createSessionElapsedStore)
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
    conversationOpen,
    itemOpen,
    newSessionMode,
    backFromItem,
    backFromNewSession,
    backToInbox,
    clearLinkedMessage,
    navigate,
    navigateToMessage,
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
  const [sessionTabRequest, setSessionTabRequest] =
    useState<SessionTabReference | null>(null)
  const [mobileNavOpen, setMobileNavOpen] = useState(false)
  const [laterExpanded, setLaterExpanded] = useState(false)
  const [doneExpanded, setDoneExpanded] = useState(false)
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
    inboxSessions,
    orderedSessions,
    collapsedLaterGroupIds,
    toggleLaterGroup,
    savedViews,
    projects,
    inboxItemCount,
    inboxSort,
    closableSessions,
  } = useAppSessionProjection({
    optimisticSessions,
    nowMs,
    inboxFilterQuery,
    laterExpanded,
    doneExpanded,
    setError,
  })
  // Set below: the navigation actions it needs come after the Later actions.
  const openSessionRef = useRef<(sessionId: string) => void>(() => undefined)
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
    openSession: (sessionId) => {
      openSessionRef.current(sessionId)
    },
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
    conversationOpen,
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
    selectedInboxRow,
    setSelectedInboxRow,
    isOpeningFromUrl,
    showMobileConversation,
    referencedSessions,
  } = useAppSelectedSession({
    sessions: sessionsWithElapsedTime,
    selectedId,
    loaded,
    navigationRows: inboxSort.navigationRows,
    navigationAnchorRows: inboxSort.navigationAnchorRows,
    navigableSessions: inboxSort.navigableSessions,
    isMobile,
    view,
    conversationOpen,
    itemOpen,
    navigate,
    openSession: openSessionInInbox,
  })
  const inboxItemPane = useInboxItemPane({
    active:
      loaded &&
      (!isMobile || itemOpen) &&
      view === 'inbox' &&
      !isInboxListHidden({ conversationOpen, newSessionMode }) &&
      !isOpeningFromUrl,
    items: inboxSort.orderedItems,
    anchorRows: inboxSort.navigationAnchorRows,
    sessions: sessionsWithElapsedTime,
    selectedId,
    selectedRow: selectedInboxRow,
    selectedGroupId,
    selectedVisibleGroupId,
    closableSessions,
    setSelectedRow: setSelectedInboxRow,
    navigate,
    phoneBack: isMobile ? backFromItem : undefined,
  })
  // The information column has no place beside an item or the empty screen.
  const conversationBesideList =
    inboxItemPane.pane === null || inboxItemPane.pane.type === 'conversation'
  const {
    closeMobileNav,
    openMobilePalette,
    openSessionFromNavigation,
    openMessageFromNavigation,
    selectInboxSavedView,
  } = useAppNavigationActions({
    navigate,
    savedViews,
    setCommandPaletteOpen,
    setInboxFilterQuery,
    setMobileNavOpen,
    openSessionInInbox,
    openMessageInInbox,
  })
  openSessionRef.current = openSessionFromNavigation
  const showMobileItem = inboxItemPane.pane?.type === 'item'
  useEffect(() => {
    if (!isMobile || showMobileConversation || showMobileItem) closeMobileNav()
  }, [closeMobileNav, isMobile, showMobileConversation, showMobileItem])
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
  const { pendingLaunch, startSessionLaunch, closeNewSession, openNewSession } =
    useAppNewSession({
      sessions: sessionsWithElapsedTime,
      newSessionMode,
      view,
      newSession,
      backFromNewSession,
      closeMobileNav,
      setCommandPaletteOpen,
      openSessionInInbox,
      openSessionFromNavigation,
      navigate,
    })
  useAppSessionNavigationEffects({
    isMobile,
    navigableSessions: inboxSort.navigableSessions,
    closableSessions: inboxItemPane.keyboard.closableSessions,
    inboxSessions,
    navigationRows: inboxSort.navigationRows,
    navigationAnchorRows: inboxItemPane.keyboard.anchorRows,
    sort: inboxSort.sort,
    inboxFilterQuery,
    conversationOpen,
    selectedId,
    selectedGroupId: inboxItemPane.keyboard.selectedGroupId,
    selectedInboxRow,
    setSelectedInboxRow,
    view,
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
    toggleSessionInfo,
    sessionInfoAvailable: conversationBesideList,
    focusComposer,
    newSessionMode,
    openNewSession,
  })
  usePendingMergeRetryNavigation({
    isMobile,
    view,
    selectedId,
    conversationOpen,
    newSessionMode,
    conversationReplaced: !conversationBesideList,
    shownItem:
      inboxItemPane.pane?.type === 'item' ? inboxItemPane.pane.item : null,
    sessions: sessionsWithElapsedTime,
    openSessionInInbox: openSessionFromNavigation,
  })
  useOpenDraftNavigation({
    sessions: sessionsWithElapsedTime,
    setSessionTabRequest,
    openSessionInInbox: openSessionFromNavigation,
  })
  return (
    <SessionElapsedStoreProvider store={sessionElapsedStore}>
      <ReferencedSessionsContext.Provider value={referencedSessions}>
        <AppWorkspace
          state={{
            isMobile,
            view,
            selectedId,
            selectedGroupId,
            listSelection: inboxItemPane.listSelection,
            itemPane: inboxItemPane.pane,
            messageId,
            linkedMessageRequestId,
            selectedSession,
            showMobileConversation,
            conversationOpen,
            newSessionMode,
            mobileNavOpen,
            sessions: sessionsWithElapsedTime,
            inboxSessions,
            sessionRefreshRevisions: sessionRevisions,
            sessionsReceivedAt,
            loaded,
            error,
            inboxFilterQuery,
            inboxSort: inboxSort.sort,
            inboxSortStorageAvailable: inboxSort.storageAvailable,
            laterExpanded,
            collapsedLaterGroupIds,
            doneExpanded,
            sessionInfoOpen,
            sessionTabRequest,
            pendingLaunch,
            projects,
            focusedProjectName,
            hideQuietProjects,
            inboxItemCount,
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
            setLaterExpanded,
            toggleLaterGroup,
            setDoneExpanded,
            setMobileNavOpen,
            setSessionInfoOpen,
            setSessionTabRequest,
            setHideQuietProjects,
            setCommandPaletteOpen,
            setFocusedProjectName,
            onStart: startSessionLaunch,
            toggleSessionInfo,
            toggleToday,
            selectInboxSavedView,
            setSelectedInboxRow,
            openSessionFromNavigation,
            openMessageFromNavigation,
            openMobilePalette,
            openNewSession,
            closeNewSession,
            openConversation,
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
      </ReferencedSessionsContext.Provider>
    </SessionElapsedStoreProvider>
  )
}
