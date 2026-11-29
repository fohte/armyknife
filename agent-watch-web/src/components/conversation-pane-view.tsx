import '#components/conversation-pane.css'
import '#components/conversation-pane-view.css'

import { Button } from '@fohte/ui/button'
import { useCallback, useEffect, useMemo, useRef, useState } from 'react'

import {
  isAsyncActionFailureStatus,
  useOptionalAsyncActionFeedback,
} from '#async-action-feedback'
import { useAgentUsageContext } from '#components/agent-usage-context'
import { ConversationPaneHeader } from '#components/conversation-pane-header'
import { createConversationTimelineGroups } from '#components/conversation-pane-timeline-messages'
import type { ConversationPaneViewProps } from '#components/conversation-pane-view-props'
import { ConversationSelectionReply } from '#components/conversation-selection-reply'
import { ConversationStatusBand } from '#components/conversation-status-band'
import { getConversationStatusBandState } from '#components/conversation-status-band-state'
import { ConversationTimeline } from '#components/conversation-timeline'
import { FileDropIndicator } from '#components/file-drop-indicator'
import { MessageComposer } from '#components/message-composer'
import { renderConversationAsyncActionItems } from '#components/render-conversation-async-action-items'
import { scrollToConversationStatusCard } from '#components/scroll-to-conversation-status-card'
import { SessionLinkElapsedSecondsContext } from '#components/session-link-elapsed-seconds'
import { SessionUsageRow } from '#components/session-usage-row'
import { useConversationLifecycleBand } from '#components/use-conversation-lifecycle-band'
import { useConversationPaneComposer } from '#components/use-conversation-pane-composer'
import { useConversationPaneInput } from '#components/use-conversation-pane-input'
import { useConversationPaneMessagePages } from '#components/use-conversation-pane-message-elements'
import { useConversationPaneScrolling } from '#components/use-conversation-pane-scrolling'
import { useConversationSelectionReply } from '#components/use-conversation-selection-reply'
import { useSessionLinkTargets } from '#session-link-targets'
import type { RewindMode } from '#types'

export function ConversationPaneView({
  session,
  actionTimelineIndex,
  vibeMode = session.vibeMode,
  sessions = [],
  sessionLinkTargets: providedSessionLinkTargets,
  messages,
  newerMessages = [],
  newerStart = 0,
  latestMessages = [],
  latestStart = 0,
  gapLoading = false,
  onLoadNewer = () => undefined,
  linkedWindow = false,
  onBackToLatest = () => undefined,
  linkedMessage = null,
  linkedMessageLookupFailed = false,
  messageImageSources,
  start = 0,
  epoch,
  olderCursor,
  hasUnansweredProposal: responseHasUnansweredProposal,
  loadingOlder = false,
  onLoadOlder = () => undefined,
  onPruneOldMessages = () => undefined,
  backgroundTasks = [],
  skills = [],
  actions,
  actionsReady = true,
  actionsSettled = true,
  isResuming = false,
  pendingPermissionActions = {},
  openInTerminalStatus = null,
  loading,
  sending = false,
  interruptPending = false,
  error,
  onClearError = () => undefined,
  onAction,
  onRefresh = () => Promise.resolve(),
  onCommandExecuted,
  onCommandStarted,
  onRewind,
  onOpenInTerminal,
  onSelectSession,
  onReviewInCrit,
  onOpenDrafts,
  editorReviewDocument,
  isMobile = false,
  statusPanelOpen = false,
  mobileStatusPanel = null,
  pullRequestListTarget = null,
  mobileWebUi = null,
  mobileUpdateNotice,
  onToggleStatusPanel = () => undefined,
  onOpenTasks = () => undefined,
  fileDropActive = false,
  onBack,
  onOpenNavigation,
  mobileNavOpen = false,
  onLater,
  onClose,
  isToday = false,
  onToggleToday,
  composerFocusRequestId = null,
  onComposerFocusRequestHandled = () => undefined,
  onRetryStuckResume = () => Promise.resolve(false),
  retryPending = false,
  sessionRefreshKey = 0,
}: ConversationPaneViewProps) {
  const actionFeedback = useOptionalAsyncActionFeedback()
  const { usage } = useAgentUsageContext()
  const [mergeBandTarget, setMergeBandTarget] = useState<HTMLDivElement | null>(
    null,
  )
  const [mobileMessageActionsIndex, setMobileMessageActionsIndex] = useState<
    number | null
  >(null)
  const sessionUsage =
    usage?.sessions.find((entry) => entry.sessionId === session.id) ?? null
  const isEnded = actions?.message === false
  const {
    lifecycleBand,
    onLifecycleAction,
    openInTerminal,
    resume,
    isResumePending,
  } = useConversationLifecycleBand({
    sessionId: session.id,
    sessionRefreshKey,
    startup: actions?.startup,
    startupAt: actions?.startupAt,
    isEnded,
    isResuming,
    endedAt: session.updatedAt,
    canResume: actions?.resume !== false,
    resumeDisabledReason: actions?.resumeDisabledReason,
    canOpenInTerminal: actions?.openInTerminal ?? false,
    isMobile,
    retryPending,
    onAction,
    onOpenInTerminal,
    onRetryStuckResume,
    onClose,
  })
  const isSessionResuming =
    isResuming || actions?.startup === 'pending' || isResumePending
  const currentDate = new Date()
  const currentYear = currentDate.getFullYear()
  const currentMonth = currentDate.getMonth()
  const currentDay = currentDate.getDate()
  const now = useMemo(
    () => new Date(currentYear, currentMonth, currentDay),
    [currentYear, currentMonth, currentDay],
  )
  const {
    draft,
    updateDraft,
    storageAvailable,
    attachments,
    error: attachmentError,
    isSending,
    isProcessingAttachments,
    onPasteFiles,
    removeAttachment,
    sendMessage,
  } = useConversationPaneComposer({
    sessionId: session.id,
    messageEnabled: actions?.message !== false,
    externalSending: sending,
    onAction: onLifecycleAction,
  })
  const {
    focusDraft,
    position: selectionReplyPosition,
    dismiss: dismissSelectionReply,
    reply: replyToSelection,
  } = useConversationSelectionReply({ draft, isMobile, updateDraft })
  const {
    loadOlder,
    onScroll,
    resumeFollowingLatest,
    scrollRef: conversationScrollRef,
  } = useConversationPaneScrolling({
    messages,
    newerMessages,
    newerStart,
    latestMessages,
    latestStart,
    loading,
    linkedMessageLookupFailed,
    linkedMessage,
    loadingOlder,
    onLoadOlder,
    onPruneOldMessages,
    sessionId: session.id,
    start,
    epoch,
    olderCursor,
    isMobile,
  })
  const handleBackToLatest = useCallback(() => {
    resumeFollowingLatest()
    onBackToLatest()
  }, [onBackToLatest, resumeFollowingLatest])
  const sessionLinkTargets = useSessionLinkTargets(
    sessions,
    providedSessionLinkTargets,
  )
  const sessionElapsedSecondsById = useMemo(
    () =>
      new Map(
        sessions.map(({ id, elapsedSeconds }) => [id, elapsedSeconds] as const),
      ),
    [sessions],
  )
  // Keep memoized message props stable while the App selection callback changes.
  const onSelectSessionRef = useRef(onSelectSession)
  onSelectSessionRef.current = onSelectSession
  const selectLinkedSession = useCallback((id: string) => {
    onSelectSessionRef.current(id)
  }, [])
  const toggleMobileMessageActions = useCallback((index: number | null) => {
    setMobileMessageActionsIndex((activeIndex) =>
      index === null || activeIndex === index ? null : index,
    )
  }, [])
  useEffect(() => {
    if (!isMobile || mobileMessageActionsIndex === null) return
    const closeOnOutsidePointerDown = (event: PointerEvent) => {
      const target = event.target
      if (
        !(target instanceof Element) ||
        target.closest('.message-actions-toolbar') === null
      ) {
        setMobileMessageActionsIndex(null)
      }
    }
    document.addEventListener('pointerdown', closeOnOutsidePointerDown, true)
    return () => {
      document.removeEventListener(
        'pointerdown',
        closeOnOutsidePointerDown,
        true,
      )
    }
  }, [isMobile, mobileMessageActionsIndex])
  const rewindMessage = useCallback(
    (
      messageId: string,
      mode: RewindMode,
      draftText: string,
      timelineIndex?: number,
    ) =>
      onRewind?.(messageId, mode, draftText, timelineIndex) ??
      Promise.resolve(false),
    [onRewind],
  )
  const messagePages = useConversationPaneMessagePages({
    sessionId: session.id,
    sessionTitle: session.title,
    onResume: resume,
    onRefresh,
    ...(messageImageSources === undefined ? {} : { messageImageSources }),
    ...(responseHasUnansweredProposal === undefined
      ? {}
      : { hasUnansweredProposal: responseHasUnansweredProposal }),
    sessionCategory: session.category,
    isCompacting: session.isCompacting === true,
    sessionEngine: session.engine,
    actions,
    actionsReady,
    isMobile,
    isSessionResuming,
    onAction,
    ...(onCommandExecuted === undefined ? {} : { onCommandExecuted }),
    ...(onCommandStarted === undefined ? {} : { onCommandStarted }),
    onOpenInTerminal: openInTerminal,
    openInTerminalStatus,
    onSelectSession: selectLinkedSession,
    onRewind: rewindMessage,
    pendingActions: pendingPermissionActions,
    sessions: sessionLinkTargets,
    now,
    isSessionEnded: isEnded && !isSessionResuming,
    conversation: { messages, start },
    newer: { messages: newerMessages, start: newerStart },
    latest: { messages: latestMessages, start: latestStart },
    messageActionsOpenAt: mobileMessageActionsIndex,
    onMobileMessageTap: toggleMobileMessageActions,
  })
  const {
    activeTool,
    conversationMessageCount,
    conversationMessageIndices,
    elements: conversationMessageElements,
    hasUnansweredProposal,
  } = messagePages.conversation
  const newerMessageElements = messagePages.newer
  const latestMessageElements = messagePages.latest
  const timelineGroups = createConversationTimelineGroups({
    conversation: {
      elements: conversationMessageElements,
      conversationMessageIndices,
    },
    newer: newerMessageElements,
    latest: latestMessageElements,
    newerStart,
    newerCount: newerMessages.length,
    latestStart,
    linkedWindow,
  })
  const conversationTimelineMessages = timelineGroups.conversation
  const newerTimelineMessages = timelineGroups.newer
  const newerGapCount = timelineGroups.gapCount
  const statusBandState = getConversationStatusBandState({
    session,
    messages,
    backgroundTasks,
    ...(activeTool === undefined ? {} : { activeTool }),
    editorReviewDocument: editorReviewDocument ?? null,
  })
  const returnToRequestCard = () => {
    scrollToConversationStatusCard(
      conversationScrollRef.current,
      statusBandState?.kind === 'permission',
    )
  }
  const {
    handlePasteFiles,
    interrupt,
    isFileDragActive,
    isInterrupting,
    onComposerKeyDown,
    onDragEnter,
    onDragOver,
    onDragLeave,
    onDrop,
  } = useConversationPaneInput({
    isMobile,
    canInterrupt: actions?.interrupt === true,
    interruptPending,
    onAction,
    onClearError,
    onPasteFiles,
    updateDraft,
    sendMessage,
  })
  const displayedError =
    attachmentError !== null && attachmentError !== '' ? attachmentError : error

  const conversationPane = (
    <section
      className="conversation-pane"
      data-mobile={isMobile ? 'true' : undefined}
      aria-label={`Conversation with ${session.title}`}
      onDragEnter={onDragEnter}
      onDragOver={onDragOver}
      onDragLeave={onDragLeave}
      onDrop={onDrop}
    >
      {fileDropActive || isFileDragActive ? (
        <FileDropIndicator
          className="conversation-drop-target"
          label="Drop images to attach"
          variant="conversation"
        />
      ) : null}
      <ConversationPaneHeader
        key={session.id}
        session={session}
        {...(actionTimelineIndex === undefined
          ? {}
          : { timelineIndex: actionTimelineIndex })}
        mergeBandTarget={mergeBandTarget}
        pullRequestListTarget={pullRequestListTarget}
        activityFailed={
          actionFeedback?.actions.some((action) =>
            isAsyncActionFailureStatus(action.status),
          ) ?? false
        }
        mobileNavOpen={mobileNavOpen}
        vibeMode={vibeMode}
        actions={actions}
        isMobile={isMobile}
        statusPanelOpen={statusPanelOpen}
        backgroundTasks={backgroundTasks}
        openInTerminalStatus={openInTerminalStatus}
        isToday={isToday}
        onAction={onAction}
        onOpenInTerminal={openInTerminal}
        onSelectSession={selectLinkedSession}
        onToggleStatusPanel={onToggleStatusPanel}
        onOpenTasks={onOpenTasks}
        {...(onToggleToday === undefined ? {} : { onToggleToday })}
        {...(onBack === undefined ? {} : { onBack })}
        {...(onOpenNavigation === undefined ? {} : { onOpenNavigation })}
        {...(onLater === undefined ? {} : { onLater })}
        {...(onClose === undefined ? {} : { onClose })}
      />
      {isMobile ? mobileUpdateNotice : null}

      <ConversationTimeline
        actions={actionFeedback?.actions ?? []}
        hasActiveTool={activeTool != null}
        hasOlderMessages={
          start > 0 || (epoch !== undefined && olderCursor != null)
        }
        loading={loading}
        loadingOlder={loadingOlder}
        isMobile={isMobile}
        messageCount={conversationMessageCount}
        messages={conversationTimelineMessages}
        newerMessages={newerTimelineMessages}
        gapCount={newerGapCount}
        gapStart={latestStart}
        gapLoading={gapLoading}
        onLoadNewer={onLoadNewer}
        onLoadOlder={loadOlder}
        onScroll={() => {
          dismissSelectionReply()
          onScroll()
        }}
        scrollRef={conversationScrollRef}
        sessionId={session.id}
        sessionTitle={session.title}
        start={start}
        trailingActions={renderConversationAsyncActionItems({
          feedback: actionFeedback,
          sessionId: session.id,
        })}
        {...(onCommandExecuted === undefined ? {} : { onCommandExecuted })}
        {...(onCommandStarted === undefined ? {} : { onCommandStarted })}
        {...(actionFeedback === null ? {} : { onRetry: actionFeedback.retry })}
      />
      {linkedWindow ? (
        <Button
          className="conversation-back-to-latest"
          type="button"
          variant="plain"
          onClick={handleBackToLatest}
        >
          Back to latest
        </Button>
      ) : null}

      <div className="conversation-merge-band-slot" ref={setMergeBandTarget} />
      {lifecycleBand ?? (
        <>
          <ConversationStatusBand
            state={statusBandState}
            elapsedSeconds={session.elapsedSeconds}
            activeTool={activeTool}
            backgroundTasks={backgroundTasks}
            isMobile={isMobile}
            {...(onReviewInCrit === undefined ? {} : { onReviewInCrit })}
            {...(onOpenDrafts === undefined ? {} : { onOpenDrafts })}
            {...(statusBandState?.kind === 'question' ||
            statusBandState?.kind === 'permission'
              ? { onReturnToCard: returnToRequestCard }
              : {})}
          />

          {!storageAvailable ? (
            <p className="conversation-error" role="status">
              Browser storage is unavailable. Drafts may not survive a page
              reload.
            </p>
          ) : null}
          <MessageComposer
            draft={draft}
            focusDraft={focusDraft}
            focusRequestId={composerFocusRequestId}
            onFocusRequestHandled={onComposerFocusRequestHandled}
            actionsSettled={actionsSettled}
            engine={session.engine}
            skills={skills}
            placeholder={
              hasUnansweredProposal
                ? 'Choose an option above, or message the session'
                : session.pullRequest
                  ? `Message PR ${String(session.pullRequest.number)}`
                  : 'Message session'
            }
            disabled={actions?.message === false}
            isSending={isSending}
            isProcessingAttachments={isProcessingAttachments}
            isMobile={isMobile}
            canInterrupt={actions?.interrupt === true}
            isInterrupting={isInterrupting || interruptPending}
            attachments={attachments}
            onDraftChange={updateDraft}
            onKeyDown={onComposerKeyDown}
            onPasteFiles={handlePasteFiles}
            onRemoveAttachment={removeAttachment}
            onSend={() => {
              void sendMessage()
            }}
            onInterrupt={() => {
              interrupt()
            }}
          />
        </>
      )}
      {displayedError != null && displayedError !== '' ? (
        <p className="conversation-error" role="alert">
          {displayedError}
        </p>
      ) : null}
      <SessionUsageRow isMobile={isMobile} usage={sessionUsage} />
      <ConversationSelectionReply
        position={selectionReplyPosition}
        onReply={replyToSelection}
      />
      {isMobile && mobileWebUi !== null ? (
        <div className="mobile-session-status-overlay">{mobileWebUi}</div>
      ) : isMobile && statusPanelOpen && mobileStatusPanel !== null ? (
        <div className="mobile-session-status-overlay">{mobileStatusPanel}</div>
      ) : null}
    </section>
  )

  return (
    <SessionLinkElapsedSecondsContext.Provider
      value={sessionElapsedSecondsById}
    >
      {conversationPane}
    </SessionLinkElapsedSecondsContext.Provider>
  )
}
