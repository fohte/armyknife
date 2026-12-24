import '#components/conversation-pane.css'
import '#components/conversation-pane-view.css'

import { Button } from '@fohte/ui/button'
import { useCallback, useEffect, useMemo, useRef, useState } from 'react'

import {
  isAsyncActionFailureStatus,
  useOptionalAsyncActionFeedback,
} from '#async-action-feedback'
import { useAgentUsageContext } from '#components/agent-usage-context'
import { ConversationLinkMissingNotice } from '#components/conversation-link-missing-notice'
import { ConversationPaneHeader } from '#components/conversation-pane-header'
import type { ConversationPaneViewProps } from '#components/conversation-pane-view-props'
import { ConversationSelectionReply } from '#components/conversation-selection-reply'
import { ConversationStatusBand } from '#components/conversation-status-band'
import { ConversationTimeline } from '#components/conversation-timeline'
import { FileDropIndicator } from '#components/file-drop-indicator'
import { MessageComposer } from '#components/message-composer'
import { PendingCards } from '#components/pending-cards'
import { scrollToConversationStatusCard } from '#components/scroll-to-conversation-status-card'
import { SessionInfoColumn } from '#components/session-info-column'
import { SessionInfoSheet } from '#components/session-info-sheet'
import { SessionLinkElapsedSecondsContext } from '#components/session-link-elapsed-seconds'
import { SessionUsageRow } from '#components/session-usage-row'
import { SessionViewPanelStack } from '#components/session-view-panel-stack'
import { useConversationLifecycleBand } from '#components/use-conversation-lifecycle-band'
import { useConversationPaneComposer } from '#components/use-conversation-pane-composer'
import { useConversationPaneInput } from '#components/use-conversation-pane-input'
import { useConversationPaneScrolling } from '#components/use-conversation-pane-scrolling'
import { useConversationPaneTimeline } from '#components/use-conversation-pane-timeline'
import { useConversationSelectionReply } from '#components/use-conversation-selection-reply'
import { useMobileMessageActions } from '#components/use-mobile-message-actions'
import { useSessionInfoLayout } from '#session-info-layout'
import type { RewindMode } from '#types'

export function ConversationPaneView(props: ConversationPaneViewProps) {
  const {
    session,
    vibeMode = session.vibeMode,
    sessions = [],
    latestStart = 0,
    linkedWindowOlderCursor,
    gapLoading = false,
    gapLoadingCount,
    onLoadNewer = () => undefined,
    linkedWindow = false,
    onBackToLatest = () => undefined,
    linkedMessageMissing = false,
    onDismissLinkedMessageMissing = () => undefined,
    linkedMessageLookupFailed = false,
    start = 0,
    epoch,
    olderCursor,
    loadingOlder = false,
    backgroundTasks = [],
    skills = [],
    actions,
    actionsReady = true,
    actionsSettled = true,
    isResuming = false,
    openInTerminalStatus = null,
    loading,
    sending = false,
    interruptPending = false,
    error,
    onClearError = () => undefined,
    onAction,
    onCommandExecuted,
    onCommandStarted,
    onRewind,
    onOpenInTerminal,
    onSelectSession,
    onOpenSessionTab,
    onReviewInCrit,
    onOpenDrafts,
    isMobile = false,
    sessionInfoOpen = false,
    sessionInfo = null,
    sessionInfoDotGroups = [],
    pullRequestListTarget = null,
    sessionTabs = [],
    activeSessionTabId = 'conversation',
    visitedSessionTabIds = new Set(['conversation']),
    sessionTabPanels = [],
    onSessionTabChange = () => undefined,
    mobileUpdateNotice,
    onToggleSessionInfo = () => undefined,
    onOpenTasks = () => undefined,
    fileDropActive = false,
    onBack,
    onOpenNavigation,
    mobileNavOpen = false,
    onLater,
    onClose,
    onRestartSession,
    isToday = false,
    onToggleToday,
    composerFocusRequestId = null,
    onComposerFocusRequestHandled = () => undefined,
    onRetryStuckResume = () => Promise.resolve(false),
    retryPending = false,
    sessionRefreshKey = 0,
    workTypes = [],
    workTypeStatus = null,
    skillModifiedAt = null,
    workTypePending = false,
    onSelectWorkType,
  } = props
  const actionFeedback = useOptionalAsyncActionFeedback()
  const sessionInfoLayout = useSessionInfoLayout()
  const { usage } = useAgentUsageContext()
  const [mergeBandTarget, setMergeBandTarget] = useState<HTMLDivElement | null>(
    null,
  )
  const [mergeConfirmationOpen, setMergeConfirmationOpen] = useState(false)
  const [pendingCardEditing, setPendingCardEditing] = useState(false)
  const [pendingCardsOpen, setPendingCardsOpen] = useState(false)
  const {
    activeIndex: mobileMessageActionsIndex,
    toggle: toggleMobileMessageActions,
  } = useMobileMessageActions(isMobile)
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
    restartWhenIdle: session.restartWhenIdle === true,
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
  } = useConversationSelectionReply({
    draft,
    isConversationTabActive: activeSessionTabId === 'conversation',
    isMobile,
    updateDraft,
  })
  const {
    loadOlder,
    onScroll,
    resumeFollowingLatest,
    scrollRef: conversationScrollRef,
  } = useConversationPaneScrolling(props)
  useEffect(() => {
    if (linkedMessageMissing) resumeFollowingLatest()
  }, [linkedMessageMissing, resumeFollowingLatest])
  const handleBackToLatest = useCallback(() => {
    resumeFollowingLatest()
    onBackToLatest()
  }, [onBackToLatest, resumeFollowingLatest])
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
  const rewindMessage = useCallback(
    (
      messageId: string,
      mode: RewindMode,
      draftText: string,
      messageTimestamp?: string,
    ) =>
      onRewind?.(messageId, mode, draftText, messageTimestamp) ??
      Promise.resolve(false),
    [onRewind],
  )
  const {
    activeTool,
    conversationMessageCount,
    conversationTimelineMessages,
    newerGapCount,
    newerTimelineMessages,
    statusBandState,
  } = useConversationPaneTimeline({
    viewProps: props,
    resume,
    isEnded,
    isSessionResuming,
    openInTerminal,
    now,
    mobileMessageActionsIndex,
    onMobileMessageTap: toggleMobileMessageActions,
    onRewind: rewindMessage,
    questionKeyboardActive: !pendingCardsOpen,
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
    attachmentError !== null && attachmentError !== ''
      ? attachmentError
      : error !== null && error !== ''
        ? error
        : linkedMessageLookupFailed
          ? 'Could not open the linked message. Reopen the link to retry.'
          : null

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
        sessionInfoOpen={sessionInfoOpen}
        onMergeConfirmationOpenChange={setMergeConfirmationOpen}
        openInTerminalStatus={openInTerminalStatus}
        isToday={isToday}
        onAction={onAction}
        onOpenInTerminal={openInTerminal}
        onSelectSession={selectLinkedSession}
        onToggleSessionInfo={onToggleSessionInfo}
        onOpenTasks={onOpenTasks}
        {...(onToggleToday === undefined ? {} : { onToggleToday })}
        {...(onBack === undefined ? {} : { onBack })}
        {...(onOpenNavigation === undefined ? {} : { onOpenNavigation })}
        {...(onLater === undefined ? {} : { onLater })}
        {...(onClose === undefined ? {} : { onClose })}
        {...(onRestartSession === undefined ? {} : { onRestartSession })}
        workTypes={workTypes}
        workTypeStatus={workTypeStatus}
        skillModifiedAt={skillModifiedAt}
        workTypePending={workTypePending}
        {...(onSelectWorkType === undefined ? {} : { onSelectWorkType })}
      />
      {isMobile ? mobileUpdateNotice : null}
      <SessionViewPanelStack
        tabs={sessionTabs}
        activeTabId={activeSessionTabId}
        visitedTabIds={visitedSessionTabIds}
        panels={sessionTabPanels}
        onSelect={onSessionTabChange}
        aside={
          isMobile ? null : (
            <SessionInfoColumn
              groups={sessionInfoDotGroups}
              open={sessionInfoOpen}
              confirming={mergeConfirmationOpen}
              layout={sessionInfoLayout}
              onToggle={onToggleSessionInfo}
            >
              {sessionInfo}
            </SessionInfoColumn>
          )
        }
      >
        <div
          className="conversation-timeline-area"
          data-linked-message-missing={
            linkedMessageMissing ? 'true' : undefined
          }
        >
          {linkedMessageMissing ? (
            <ConversationLinkMissingNotice
              onDismiss={onDismissLinkedMessageMissing}
            />
          ) : null}
          <ConversationTimeline
            actions={actionFeedback?.actions ?? []}
            hasActiveTool={activeTool != null}
            hasOlderMessages={
              linkedWindow
                ? linkedWindowOlderCursor != null
                : start > 0 || (epoch !== undefined && olderCursor != null)
            }
            loading={loading}
            loadingOlder={loadingOlder}
            isMobile={isMobile}
            messageCount={conversationMessageCount}
            messages={conversationTimelineMessages}
            newerMessages={newerTimelineMessages}
            gapCount={newerGapCount}
            gapStart={linkedWindow ? latestStart : 0}
            gapLoading={gapLoading}
            {...(gapLoadingCount === undefined ? {} : { gapLoadingCount })}
            onLoadNewer={onLoadNewer}
            onLoadOlder={loadOlder}
            onScroll={() => {
              dismissSelectionReply()
              onScroll()
            }}
            {...(linkedMessageMissing
              ? { onUserScroll: onDismissLinkedMessageMissing }
              : {})}
            scrollRef={conversationScrollRef}
            sessionId={session.id}
            sessionTitle={session.title}
            {...(onCommandExecuted === undefined ? {} : { onCommandExecuted })}
            {...(onCommandStarted === undefined ? {} : { onCommandStarted })}
            {...(actionFeedback === null
              ? {}
              : { actionHandlers: actionFeedback })}
          />
          {linkedWindow ? (
            <Button
              className="conversation-back-to-latest"
              type="button"
              variant="outline"
              onClick={handleBackToLatest}
            >
              Back to latest ↓
            </Button>
          ) : null}
        </div>

        <div
          className="conversation-merge-band-slot"
          ref={setMergeBandTarget}
        />
        {lifecycleBand}
        <PendingCards
          // Each conversation opens with the line closed.
          key={session.id}
          session={session}
          sessions={sessions}
          cards={props.pendingDescendantCards ?? []}
          {...(props.pendingCardOperationKeys === undefined
            ? {}
            : { pendingCardOperationKeys: props.pendingCardOperationKeys })}
          requestedKey={props.requestedCardKey ?? null}
          {...(props.onRequestedCardKeyHandled === undefined
            ? {}
            : { onRequestedKeyHandled: props.onRequestedCardKeyHandled })}
          isMobile={isMobile}
          hiddenReviews={isEnded || actions?.startup === 'stuck'}
          onOpenChange={setPendingCardsOpen}
          actions={actions}
          actionsReady={actionsReady}
          onAction={onAction}
          onSelectSession={selectLinkedSession}
          {...(onOpenSessionTab === undefined ? {} : { onOpenSessionTab })}
          onCardEditingChange={setPendingCardEditing}
          {...(onCommandExecuted === undefined ? {} : { onCommandExecuted })}
          {...(onCommandStarted === undefined ? {} : { onCommandStarted })}
        />
        {lifecycleBand === null ? (
          <>
            <ConversationStatusBand
              state={statusBandState}
              elapsedSeconds={session.elapsedSeconds}
              sessionId={session.id}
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
            {isMobile && pendingCardEditing ? null : (
              <MessageComposer
                draft={draft}
                focusDraft={focusDraft}
                focusRequestId={composerFocusRequestId}
                onFocusRequestHandled={onComposerFocusRequestHandled}
                actionsSettled={actionsSettled}
                engine={session.engine}
                skills={skills}
                placeholder={
                  session.pullRequest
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
            )}
          </>
        ) : null}
        {displayedError != null && displayedError !== '' ? (
          <p className="conversation-error" role="alert">
            {displayedError}
          </p>
        ) : null}
        <SessionUsageRow
          isMobile={isMobile}
          skillModifiedAt={skillModifiedAt}
          usage={sessionUsage}
          workTypeStatus={workTypeStatus}
        />
        <ConversationSelectionReply
          position={selectionReplyPosition}
          onReply={replyToSelection}
        />
      </SessionViewPanelStack>
      {isMobile && sessionInfo !== null ? (
        <SessionInfoSheet title={session.title} onClose={onToggleSessionInfo}>
          {sessionInfo}
        </SessionInfoSheet>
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
