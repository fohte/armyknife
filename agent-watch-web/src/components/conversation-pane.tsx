import {
  type ReactNode,
  useCallback,
  useEffect,
  useMemo,
  useOptimistic,
  useRef,
} from 'react'

import { BackgroundTaskElapsedStartedAtProvider } from '#components/background-task-elapsed-context'
import { commandResultMatchesCommands } from '#components/command-result-message'
import { ConversationPaneView } from '#components/conversation-pane-view'
import { MarkdownSessionLinksProvider } from '#components/markdown-message'
import { ReferencesAsWritten } from '#components/markdown-reference-links'
import { ResizableColumns } from '#components/resizable-columns'
import { ReviewDocumentFocus } from '#components/review-document-focus'
import { SessionStatusPanel } from '#components/session-status-panel'
import type { SessionTabReference } from '#components/session-view-tabs'
import { useConversationCards } from '#components/use-conversation-cards'
import type { LinkedConversationMessage } from '#components/use-conversation-message-highlight'
import { useConversationPaneActions } from '#components/use-conversation-pane-actions'
import { useConversationPaneData } from '#components/use-conversation-pane-data'
import { useConversationPaneOperation } from '#components/use-conversation-pane-operation'
import { useConversationPanePendingPermissionActions } from '#components/use-conversation-pane-pending-permission-actions'
import { useConversationPaneResumeRetry } from '#components/use-conversation-pane-resume-retry'
import { useConversationPaneTerminalAction } from '#components/use-conversation-pane-terminal-action'
import { useConversationSessionTabs } from '#components/use-conversation-session-tabs'
import { useConversationStatusPanel } from '#components/use-conversation-status-panel'
import { useLinkedMessageMissingNotice } from '#components/use-linked-message-missing-notice'
import { useReviewDocumentSummaries } from '#components/use-review-document-summaries'
import {
  type SessionTreeCallbacks,
  useSessionTree,
} from '#components/use-session-tree'
import { useSessionWorkType } from '#components/use-session-work-type'
import { useStartupDeadlineRefresh } from '#components/use-startup-deadline-refresh'
import { useSessionLinkTargets } from '#session-link-targets'
import { useSessionOperations } from '#session-operation-context'
import {
  applyConversationOperation,
  type SessionOperation,
} from '#session-operations'
import type { SessionTreeViewState } from '#session-tree-model'
import type { Session, SessionTreeNode } from '#types'

const EMPTY_SESSIONS: readonly Session[] = []

type ConversationPaneProps = {
  session: Session
  sessions?: readonly Session[]
  initialSessionTree?: readonly SessionTreeNode[] | null
  initialSessionTreeError?: string | null
  initialSessionTreeViewState?: SessionTreeViewState | null
  shouldSkipSessionTreeFetch?: boolean
  sessionTreeRefreshKey: number
  onSessionTreeViewStateChange?: (
    selectedSessionId: string,
    state: SessionTreeViewState,
  ) => void
  refreshKey: number
  linkedMessage?: LinkedConversationMessage | null
  onSelectSession: (id: string) => void
  onOpenSessionTab?: (sessionId: string, tabId: string) => void
  onSessionViewChange?: (sessionId: string, tabId: string) => void
  sessionTabRequest?: SessionTabReference | null
  onSessionTabRequestHandled?: () => void
  onSelectMessage?: (sessionId: string, messageId: string) => void
  isMobile?: boolean
  statusPanelOpen?: boolean
  onToggleStatusPanel?: () => void
  onCloseStatusPanel?: () => void
  onBack?: () => void
  onOpenNavigation?: () => void
  mobileNavOpen?: boolean
  onLater?: () => void
  onClose?: () => void
  onRestartSession?: (
    sessionId: string,
    mode?: 'immediate' | 'whenIdle',
  ) => undefined | Promise<string | null>
  onOptimisticSessionOperation?: (operation: SessionOperation) => void
  isToday?: boolean
  onToggleToday?: (isToday: boolean) => void
  composerFocusRequestId?: number | null
  onComposerFocusRequestHandled?: (requestId: number) => void
  mobileUpdateNotice?: ReactNode
} & SessionTreeCallbacks

export function ConversationPane({
  session,
  sessions = EMPTY_SESSIONS,
  initialSessionTree = null,
  initialSessionTreeError = null,
  initialSessionTreeViewState = null,
  shouldSkipSessionTreeFetch = false,
  sessionTreeRefreshKey,
  onSessionTreeLoaded,
  onSessionTreeRequestStarted,
  onSessionTreeRequestFailed,
  onSessionTreeViewStateChange,
  refreshKey,
  linkedMessage = null,
  onSelectSession,
  onOpenSessionTab,
  onSessionViewChange,
  sessionTabRequest = null,
  onSessionTabRequestHandled,
  onSelectMessage,
  isMobile = false,
  statusPanelOpen = false,
  onToggleStatusPanel = () => undefined,
  onCloseStatusPanel = () => undefined,
  onBack = () => undefined,
  onOpenNavigation,
  mobileNavOpen = false,
  onLater = () => undefined,
  onClose,
  onRestartSession,
  onOptimisticSessionOperation,
  isToday = false,
  onToggleToday = () => undefined,
  composerFocusRequestId = null,
  onComposerFocusRequestHandled = () => undefined,
  mobileUpdateNotice,
}: ConversationPaneProps) {
  const {
    dismiss: dismissLinkedMessageMissing,
    isMissing: linkedMessageMissing,
    onMessageMissing: onLinkedMessageMissing,
  } = useLinkedMessageMissingNotice({
    sessionId: session.id,
    linkedMessage,
  })
  const sessionLinkTargets = useSessionLinkTargets(sessions)
  const onSelectSessionRef = useRef(onSelectSession)
  onSelectSessionRef.current = onSelectSession
  const selectLinkedSession = useCallback((id: string) => {
    onSelectSessionRef.current(id)
  }, [])
  const { pendingOperations, run, confirm } = useSessionOperations()
  const { sessionTree, sessionTreeError } = useSessionTree({
    session,
    initialSessionTree,
    initialSessionTreeError,
    shouldSkipSessionTreeFetch,
    refreshKey: sessionTreeRefreshKey,
    onSessionTreeLoaded,
    onSessionTreeRequestStarted,
    onSessionTreeRequestFailed,
  })
  const {
    actions,
    actionsReady,
    actionsSettled,
    clearErrors,
    conversation,
    conversationRef,
    currentSessionId,
    error,
    loadOlder,
    loadNewer,
    loadWindowOlder,
    newerMessages,
    newerMessageImageSources,
    newerStart,
    latestStart,
    loadingNewer,
    loadingNewerCount,
    linkedWindow,
    linkedWindowEpoch,
    linkedWindowMessages,
    linkedWindowMessageImageSources,
    linkedWindowOlderCursor,
    linkedWindowStart,
    loadingWindowOlder,
    linkedMessageLookupFailed,
    linkedMessageLookupPending,
    exitLinkedWindow,
    loading,
    loadingOlder,
    messagesLoadedAt,
    pruneOldMessages,
    refresh,
    refreshActions,
    refreshForOperation,
    setError,
  } = useConversationPaneData({
    sessionId: session.id,
    linkedMessageId: linkedMessage?.id ?? null,
    linkedMessageRequestId: linkedMessage?.requestId ?? 0,
    ...(linkedMessage === null ? {} : { onLinkedMessageMissing }),
    refreshKey,
    pendingOperations,
    confirm,
  })
  const workType = useSessionWorkType({
    sessionId: session.id,
    sessionTitle: session.title,
    refreshKey,
  })
  useStartupDeadlineRefresh({
    startup: actions?.startup,
    startupAt: actions?.startupAt,
    refreshActions,
  })
  const [optimisticConversation, dispatchConversationOperation] = useOptimistic(
    conversation,
    (current, operation: SessionOperation) =>
      applyConversationOperation(current, operation, session.id),
  )
  const pendingConversationOperations = useMemo(
    () =>
      pendingOperations.filter(({ operation }) => {
        if (operation.sessionId === session.id) return true
        if (
          operation.type !== 'proposal_answer' &&
          operation.type !== 'todo_resolve' &&
          operation.type !== 'todo_fold'
        ) {
          return false
        }
        return (
          conversation.pendingDescendantCards?.some(
            (card) =>
              card.sessionId === operation.sessionId &&
              card.item.type ===
                (operation.type === 'proposal_answer' ? 'proposal' : 'todo') &&
              card.item.seq === operation.seq,
          ) === true
        )
      }),
    [conversation.pendingDescendantCards, pendingOperations, session.id],
  )
  const nextMessageCountBefore = useRef<number | null>(null)
  useEffect(() => {
    nextMessageCountBefore.current = pendingConversationOperations.reduce(
      (nextCount, pending) =>
        pending.operation.type === 'message' &&
        pending.operation.messageCountBefore !== undefined
          ? Math.max(nextCount, pending.operation.messageCountBefore + 1)
          : nextCount,
      conversation.total,
    )
  }, [conversation.total, pendingConversationOperations])
  const displayedConversation = useMemo(
    () =>
      pendingConversationOperations.reduce(
        (current, { operation }) =>
          applyConversationOperation(current, operation, session.id),
        optimisticConversation,
      ),
    [optimisticConversation, pendingConversationOperations, session.id],
  )
  const cards = useConversationCards({
    sessionId: session.id,
    loadedCards: conversation.pendingDescendantCards,
    displayedCards: displayedConversation.pendingDescendantCards,
    operations: pendingConversationOperations,
    linkedMessage,
    linkedMessageSettled:
      !loading && !linkedMessageLookupPending && !linkedMessageLookupFailed,
    onSelectMessage,
  })
  const { onOpenInTerminal, openInTerminalStatus } =
    useConversationPaneTerminalAction({
      sessionId: session.id,
      currentSessionId,
      run,
    })
  const setPaneError = useCallback(
    (nextError: string | null) => {
      if (nextError === null) {
        clearErrors()
      } else {
        setError(nextError)
      }
    },
    [clearErrors, setError],
  )
  const { retryResume, isRetrying: isRetryingResume } =
    useConversationPaneResumeRetry({
      sessionId: session.id,
      sessionTitle: session.title,
      refreshActions,
      setError: setPaneError,
      run,
    })
  const onCommandStarted = useCallback(
    () =>
      conversationRef.current.start + conversationRef.current.messages.length,
    [conversationRef],
  )
  const onCommandExecuted = useCallback(
    async (commands: readonly string[], startIndex: number | null) => {
      await refresh()
      const current = conversationRef.current
      const index = current.messages.findLastIndex(
        (message, localIndex) =>
          (startIndex === null || current.start + localIndex >= startIndex) &&
          commandResultMatchesCommands(message, commands),
      )
      return index < 0 ? null : current.start + index
    },
    [conversationRef, refresh],
  )

  const { onRewind } = useConversationPaneActions({
    sessionId: session.id,
    sessionTitle: session.title,
    run,
    refresh: () => {
      void refresh()
    },
    setError: setPaneError,
    onSelectSession,
  })
  const { error: operationError, onAction } = useConversationPaneOperation({
    sessionId: session.id,
    conversationRef,
    nextMessageCountBefore,
    dispatchConversationOperation,
    onOptimisticSessionOperation,
    refreshForOperation,
    clearErrors,
    run,
  })
  const pendingPermissionActions = useConversationPanePendingPermissionActions(
    session.id,
    pendingOperations,
  )
  const displayOpenInTerminalStatus = pendingOperations.some(
    ({ operation }) =>
      operation.sessionId === session.id && operation.type === 'focus',
  )
    ? { state: 'sending' as const }
    : openInTerminalStatus
  const interruptPending = pendingOperations.some(
    ({ operation }) =>
      operation.sessionId === session.id && operation.type === 'interrupt',
  )
  const { messages, backgroundTasks } = displayedConversation
  const {
    summaries: reviewDocumentSummaries,
    retrySummaries: retryReviewDocumentSummaries,
  } = useReviewDocumentSummaries(session)
  const {
    activeTabId,
    sessionTabs,
    sessionTabPanels,
    selectedSessionTabId,
    visitedSessionTabIds,
    selectSessionTab,
    isReviewFocusOpen,
    reviewFocusBody,
    onCloseReviewFocus,
    onOpenCrit,
    onOpenWebUi,
    onTabChange,
    tabs: panelTabs,
    pullRequestListTarget,
  } = useConversationStatusPanel({
    session,
    sessionRefreshRevision: refreshKey,
    reviewDocumentSummaries,
    onRetryReviewDocumentSummaries: retryReviewDocumentSummaries,
    backgroundTasks,
    sessionTree,
    sessionTreeError,
    sessionTreeViewState: initialSessionTreeViewState,
    onSessionTreeViewStateChange: (state) =>
      onSessionTreeViewStateChange?.(session.id, state),
    onSelectSession,
    isMobile,
    statusPanelOpen,
    onCloseStatusPanel,
    onAction,
  })
  const { openSessionView, openCrit, openWebUi } = useConversationSessionTabs({
    sessionId: session.id,
    sessionTabs,
    selectedSessionTabId,
    selectSessionTab,
    isMobile,
    statusPanelOpen,
    onCloseStatusPanel,
    sessionTabRequest,
    ...(onSessionTabRequestHandled === undefined
      ? {}
      : { onSessionTabRequestHandled }),
    ...(onSessionViewChange === undefined ? {} : { onSessionViewChange }),
    onOpenCrit,
    onOpenWebUi,
  })
  const statusPanel = statusPanelOpen ? (
    <SessionStatusPanel
      tabs={panelTabs}
      activeTabId={activeTabId}
      onTabChange={onTabChange}
      onClose={onCloseStatusPanel}
      sessionTitle={session.title}
      size={isMobile ? 'phone' : 'desktop'}
    />
  ) : null

  const conversationView = (
    <ConversationPaneView
      session={session}
      linkedMessage={linkedMessage}
      linkedMessageMissing={linkedMessageMissing}
      onDismissLinkedMessageMissing={dismissLinkedMessageMissing}
      linkedMessageLookupPending={linkedMessageLookupPending}
      linkedMessageLookupFailed={linkedMessageLookupFailed}
      vibeMode={conversation.vibeMode ?? session.vibeMode}
      sessions={sessions}
      messages={messages}
      {...cards.viewProps}
      {...(displayedConversation.pendingDescendantCards === undefined
        ? {}
        : {
            pendingDescendantCards:
              displayedConversation.pendingDescendantCards,
          })}
      newerMessages={newerMessages}
      newerMessageImageSources={newerMessageImageSources}
      newerStart={newerStart}
      latestStart={latestStart}
      linkedWindowMessages={linkedWindowMessages}
      linkedWindowStart={linkedWindowStart}
      linkedWindowEpoch={linkedWindowEpoch}
      linkedWindowOlderCursor={linkedWindowOlderCursor}
      linkedWindowMessageImageSources={linkedWindowMessageImageSources}
      gapLoading={loadingNewer}
      gapLoadingCount={loadingNewerCount}
      onLoadNewer={loadNewer}
      linkedWindow={linkedWindow}
      onBackToLatest={exitLinkedWindow}
      {...(displayedConversation.messageImageSources === undefined
        ? {}
        : { messageImageSources: displayedConversation.messageImageSources })}
      start={displayedConversation.start}
      epoch={conversation.epoch}
      olderCursor={conversation.olderCursor}
      loadingOlder={linkedWindow ? loadingWindowOlder : loadingOlder}
      onLoadOlder={linkedWindow ? loadWindowOlder : loadOlder}
      onPruneOldMessages={pruneOldMessages}
      backgroundTasks={backgroundTasks}
      skills={conversation.skills ?? []}
      actions={actions}
      actionsReady={actionsReady}
      actionsSettled={actionsSettled}
      composerFocusRequestId={composerFocusRequestId}
      onComposerFocusRequestHandled={onComposerFocusRequestHandled}
      mobileUpdateNotice={isMobile ? mobileUpdateNotice : undefined}
      pendingPermissionActions={pendingPermissionActions}
      openInTerminalStatus={displayOpenInTerminalStatus}
      interruptPending={interruptPending}
      loading={loading}
      error={operationError ?? error}
      onClearError={() => {
        clearErrors()
      }}
      onAction={onAction}
      onRefresh={refresh}
      onRetryStuckResume={retryResume}
      retryPending={isRetryingResume}
      sessionRefreshKey={refreshKey}
      onCommandExecuted={onCommandExecuted}
      onCommandStarted={onCommandStarted}
      onRewind={onRewind}
      onOpenInTerminal={onOpenInTerminal}
      onSelectSession={selectLinkedSession}
      {...(onOpenSessionTab === undefined ? {} : { onOpenSessionTab })}
      onReviewInCrit={openCrit}
      reviewDocumentSummaries={reviewDocumentSummaries}
      onOpenDrafts={() => {
        openSessionView('review-document')
      }}
      onOpenTasks={() => {
        onTabChange('tasks')
        if (!statusPanelOpen) onToggleStatusPanel()
      }}
      isMobile={isMobile}
      statusPanelOpen={statusPanelOpen}
      onToggleStatusPanel={onToggleStatusPanel}
      mobileStatusPanel={statusPanel}
      pullRequestListTarget={pullRequestListTarget}
      mobileNavOpen={mobileNavOpen}
      sessionTabs={sessionTabs}
      activeSessionTabId={selectedSessionTabId}
      visitedSessionTabIds={visitedSessionTabIds}
      sessionTabPanels={sessionTabPanels}
      onSessionTabChange={openSessionView}
      onBack={onBack}
      {...(onOpenNavigation === undefined ? {} : { onOpenNavigation })}
      onLater={onLater}
      {...(onClose === undefined ? {} : { onClose })}
      {...(onRestartSession === undefined ? {} : { onRestartSession })}
      isToday={isToday}
      onToggleToday={onToggleToday}
      workTypes={workType.workTypes}
      workTypeStatus={workType.status}
      skillModifiedAt={workType.skillModifiedAt}
      workTypePending={workType.pending}
      onSelectWorkType={workType.setWorkType}
    />
  )

  const conversationLayout = isMobile ? (
    conversationView
  ) : (
    <div className="conversation-status-panel-container">
      <ResizableColumns
        first={conversationView}
        second={statusPanel}
        overlaySecondPane
        storageKey="agent-watch:conversation-width"
        firstSize={560}
        firstMinSize={240}
        secondMinSize={300}
        label="Resize conversation and status panel"
      />
    </div>
  )

  return (
    <MarkdownSessionLinksProvider
      sessions={sessionLinkTargets}
      isMobile={isMobile}
      onSelectSession={selectLinkedSession}
      {...(onSelectMessage === undefined
        ? {}
        : { onSelectMessage, onSelectCard: cards.selectCard })}
      webUis={session.webUis ?? []}
      onOpenWebUi={(webUi, url) => {
        openWebUi(webUi, url)
      }}
    >
      <BackgroundTaskElapsedStartedAtProvider value={messagesLoadedAt}>
        {isReviewFocusOpen && reviewFocusBody !== null ? (
          <ReferencesAsWritten value>
            <ReviewDocumentFocus
              sessionTitle={session.title}
              body={reviewFocusBody}
              onBack={onCloseReviewFocus}
            />
          </ReferencesAsWritten>
        ) : (
          conversationLayout
        )}
      </BackgroundTaskElapsedStartedAtProvider>
    </MarkdownSessionLinksProvider>
  )
}
