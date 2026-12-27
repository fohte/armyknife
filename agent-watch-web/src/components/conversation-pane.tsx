import { type ReactNode, useCallback, useRef } from 'react'

import { BackgroundTaskElapsedStartedAtProvider } from '#components/background-task-elapsed-context'
import { ConversationPaneView } from '#components/conversation-pane-view'
import { MarkdownSessionLinksProvider } from '#components/markdown-message'
import type { SessionTabReference } from '#components/session-view-tabs'
import { useConversationCards } from '#components/use-conversation-cards'
import type { LinkedConversationMessage } from '#components/use-conversation-message-highlight'
import { useConversationPaneActions } from '#components/use-conversation-pane-actions'
import { useConversationPaneSession } from '#components/use-conversation-pane-session'
import { useConversationPanels } from '#components/use-conversation-panels'
import { useConversationSessionTabs } from '#components/use-conversation-session-tabs'
import { useLinkedMessageMissingNotice } from '#components/use-linked-message-missing-notice'
import { useOwnMessageJump } from '#components/use-own-message-jump'
import { useOwnMessageList } from '#components/use-own-message-list'
import { useReviewDocumentSummaries } from '#components/use-review-document-summaries'
import {
  type SessionTreeCallbacks,
  useSessionTree,
} from '#components/use-session-tree'
import { useSessionWorkType } from '#components/use-session-work-type'
import { useSessionLinkTargets } from '#session-link-targets'
import type { SessionOperation } from '#session-operations'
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
  sessionTabRequest?: SessionTabReference | null
  onSessionTabRequestHandled?: () => void
  onSelectMessage?: (sessionId: string, messageId: string) => void
  isMobile?: boolean
  sessionInfoOpen?: boolean
  onToggleSessionInfo?: () => void
  onCloseSessionInfo?: () => void
  onBack?: () => void
  onOpenNavigation?: () => void
  mobileNavOpen?: boolean
  starredSessionReplied?: boolean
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
  sessionTabRequest = null,
  onSessionTabRequestHandled,
  onSelectMessage,
  isMobile = false,
  sessionInfoOpen = false,
  onToggleSessionInfo = () => undefined,
  onCloseSessionInfo = () => undefined,
  onBack = () => undefined,
  onOpenNavigation,
  mobileNavOpen = false,
  starredSessionReplied = false,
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
  const ownMessageJump = useOwnMessageJump(session.id, linkedMessage)
  const openedMessage = ownMessageJump.linkedMessage
  const {
    dismiss: dismissLinkedMessageMissing,
    isMissing: linkedMessageMissing,
    onMessageMissing: onLinkedMessageMissing,
  } = useLinkedMessageMissingNotice({
    sessionId: session.id,
    linkedMessage: openedMessage,
  })
  const sessionLinkTargets = useSessionLinkTargets(sessions)
  const onSelectSessionRef = useRef(onSelectSession)
  onSelectSessionRef.current = onSelectSession
  const selectLinkedSession = useCallback((id: string) => {
    onSelectSessionRef.current(id)
  }, [])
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
    run,
    pendingConversationOperations,
    displayedConversation,
    onOpenInTerminal,
    openInTerminalStatus,
    setPaneError,
    retryResume,
    isRetryingResume,
    onCommandStarted,
    onCommandExecuted,
    operationError,
    onAction,
    pendingPermissionActions,
    interruptPending,
  } = useConversationPaneSession({
    session,
    refreshKey,
    linkedMessage: openedMessage,
    onLinkedMessageMissing,
    onOptimisticSessionOperation,
  })
  const ownMessageList = useOwnMessageList({
    sessionId: session.id,
    conversation,
    messages: displayedConversation.messages,
    loaded: messagesLoadedAt !== null,
    linkedWindow: linkedWindow
      ? {
          latestStart,
          window: {
            start: linkedWindowStart,
            messages: linkedWindowMessages,
          },
          newer: { start: newerStart, messages: newerMessages },
        }
      : null,
  })
  const workType = useSessionWorkType({
    sessionId: session.id,
    sessionTitle: session.title,
    refreshKey,
  })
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
  const { messages, backgroundTasks } = displayedConversation
  const {
    summaries: reviewDocumentSummaries,
    retrySummaries: retryReviewDocumentSummaries,
  } = useReviewDocumentSummaries(session)
  const {
    sessionTabs,
    sessionTabPanels,
    selectedSessionTabId,
    isWebUiFullScreen,
    visitedSessionTabIds,
    selectSessionTab,
    onOpenCrit,
    onOpenWebUi,
    sessionInfo,
    sessionInfoDotGroups,
    onRevealTasks,
    pullRequestListTarget,
    onSelectDraft,
  } = useConversationPanels({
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
    sessionInfoOpen,
    onCloseSessionInfo,
    onAction,
  })
  const { openSessionView, openCrit, openWebUi } = useConversationSessionTabs({
    sessionId: session.id,
    sessionTabs,
    selectSessionTab,
    isWebUiFullScreen,
    isMobile,
    sessionInfoOpen,
    onCloseSessionInfo,
    sessionTabRequest,
    ...(onSessionTabRequestHandled === undefined
      ? {}
      : { onSessionTabRequestHandled }),
    onSelectDraft,
    onOpenCrit,
    onOpenWebUi,
  })
  const conversationView = (
    <ConversationPaneView
      session={session}
      linkedMessage={openedMessage}
      ownMessageSource={{
        sessionId: session.id,
        ...ownMessageList,
        open: (messageId) => {
          // A link that failed to open is never consumed, and would win.
          if (linkedMessageLookupFailed) linkedMessage?.onConsumed()
          ownMessageJump.open(messageId)
        },
        cancel: ownMessageJump.cancel,
        opening: ownMessageJump.opening,
        linkOpening: linkedMessage !== null && !linkedMessageLookupFailed,
        interruptions: ownMessageJump.interruptions,
        setError: setPaneError,
      }}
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
      onBackToLatest={() => {
        // Gives up whatever is still on its way, a link or a key press.
        ownMessageJump.cancel()
        linkedMessage?.onConsumed()
        exitLinkedWindow()
      }}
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
      openInTerminalStatus={openInTerminalStatus}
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
        onRevealTasks()
        if (!sessionInfoOpen) onToggleSessionInfo()
      }}
      isMobile={isMobile}
      sessionInfoOpen={sessionInfoOpen}
      onToggleSessionInfo={onToggleSessionInfo}
      sessionInfo={sessionInfo}
      sessionInfoDotGroups={sessionInfoDotGroups}
      pullRequestListTarget={pullRequestListTarget}
      mobileNavOpen={mobileNavOpen}
      starredSessionReplied={starredSessionReplied}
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
        {conversationView}
      </BackgroundTaskElapsedStartedAtProvider>
    </MarkdownSessionLinksProvider>
  )
}
