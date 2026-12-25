import '#components/conversation-pane.css'
import '#components/conversation-pane-view.css'
import '#components/conversation-merge-band-slot.css'
import '#components/conversation-keyboard.css'

import { useCallback, useEffect, useMemo, useRef, useState } from 'react'

import {
  useHasFailedAsyncAction,
  useOptionalAsyncActionFeedback,
} from '#async-action-feedback'
import { useAgentUsageContext } from '#components/agent-usage-context'
import { ConversationBackToLatest } from '#components/conversation-back-to-latest'
import { ConversationLinkMissingNotice } from '#components/conversation-link-missing-notice'
import { ConversationOwnMessageBand } from '#components/conversation-own-message-band'
import { ConversationPaneHeader } from '#components/conversation-pane-header'
import type { ConversationPaneViewProps } from '#components/conversation-pane-view-props'
import { ConversationSelectionReply } from '#components/conversation-selection-reply'
import { ConversationStatusBand } from '#components/conversation-status-band'
import { ConversationTimeline } from '#components/conversation-timeline'
import { FileDropIndicator } from '#components/file-drop-indicator'
import { MessageComposer } from '#components/message-composer'
import { PendingCards } from '#components/pending-cards'
import { PinnableSessionInfoColumn } from '#components/pinnable-session-info-column'
import { scrollToConversationStatusCard } from '#components/scroll-to-conversation-status-card'
import { SessionInfoSheet } from '#components/session-info-sheet'
import {
  SessionLinkElapsedSecondsContext,
  useSessionElapsedSecondsById,
} from '#components/session-link-elapsed-seconds'
import { SessionUsageRow } from '#components/session-usage-row'
import { SessionViewPanelStack } from '#components/session-view-panel-stack'
import { useBackToLatestKeyboard } from '#components/use-back-to-latest-keyboard'
import {
  keepCardFieldFocused,
  useConversationKeyboard,
} from '#components/use-conversation-keyboard'
import {
  sessionLifecycleOptions,
  useConversationLifecycleBand,
} from '#components/use-conversation-lifecycle-band'
import { useConversationPaneScrolling } from '#components/use-conversation-pane-scrolling'
import { useConversationPaneTimeline } from '#components/use-conversation-pane-timeline'
import { useConversationSelectionReply } from '#components/use-conversation-selection-reply'
import { useKeyboardDismiss } from '#components/use-keyboard-dismiss'
import { MAX_LINKED_MESSAGE_PAGE_SIZE } from '#components/use-linked-message-window-pagination'
import { useMobileMessageActions } from '#components/use-mobile-message-actions'
import { useSessionReplyComposer } from '#components/use-session-reply-composer'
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
    defaultTypingIn,
  } = props
  const actionFeedback = useOptionalAsyncActionFeedback()
  const activityFailed = useHasFailedAsyncAction()
  const { usage } = useAgentUsageContext()
  const [mergeBandTarget, setMergeBandTarget] = useState<HTMLDivElement | null>(
    null,
  )
  const [mergeConfirmationOpen, setMergeConfirmationOpen] = useState(false)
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
    ...sessionLifecycleOptions(session, actions ?? null),
    sessionRefreshKey,
    isResuming,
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
    attachmentError,
    isFileDragActive,
    dragHandlers,
    composerProps,
  } = useSessionReplyComposer({
    session,
    actions: actions ?? null,
    actionsSettled,
    skills,
    isMobile,
    externalSending: sending,
    interruptPending,
    onAction: onLifecycleAction,
    onClearError,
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
    ownMessageMove,
  } = useConversationPaneScrolling(props)
  const paneRef = useRef<HTMLElement>(null)
  const keyboardDismiss = useKeyboardDismiss(isMobile)
  const keyboard = useConversationKeyboard({
    isMobile,
    paneRef,
    scrollRef: conversationScrollRef,
    resumeFollowingLatest,
    defaultTypingIn,
  })
  useEffect(() => {
    if (linkedMessageMissing) resumeFollowingLatest()
  }, [linkedMessageMissing, resumeFollowingLatest])
  const handleBackToLatest = useCallback(() => {
    ownMessageMove.giveUp()
    resumeFollowingLatest()
    onBackToLatest()
  }, [onBackToLatest, ownMessageMove, resumeFollowingLatest])
  useBackToLatestKeyboard({
    isConversationTabActive: activeSessionTabId === 'conversation',
    isMobile,
    linkedWindow,
    scrollRef: conversationScrollRef,
    onBackToLatest: handleBackToLatest,
  })
  const sessionElapsedSecondsById = useSessionElapsedSecondsById(sessions)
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
    ownMessageMove.announceMove()
    scrollToConversationStatusCard(
      conversationScrollRef.current,
      statusBandState?.kind === 'permission',
    )
  }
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
      ref={paneRef}
      className="conversation-pane"
      data-keyboard={keyboard ?? undefined}
      data-mobile={isMobile ? 'true' : undefined}
      aria-label={`Conversation with ${session.title}`}
      {...dragHandlers}
      {...keyboardDismiss}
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
        activityFailed={activityFailed}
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
            <PinnableSessionInfoColumn
              groups={sessionInfoDotGroups}
              open={sessionInfoOpen}
              confirming={mergeConfirmationOpen}
              onToggle={onToggleSessionInfo}
            >
              {sessionInfo}
            </PinnableSessionInfoColumn>
          )
        }
      >
        <div
          className="conversation-timeline-area"
          onMouseDown={keyboard === 'card' ? keepCardFieldFocused : undefined}
          data-linked-message-missing={
            linkedMessageMissing ? 'true' : undefined
          }
          data-linked-window={linkedWindow ? 'true' : undefined}
        >
          {linkedMessageMissing ? (
            <ConversationLinkMissingNotice
              onDismiss={onDismissLinkedMessageMissing}
            />
          ) : null}
          <ConversationOwnMessageBand
            scrollRef={conversationScrollRef}
            hidden={keyboard !== null}
            source={props.ownMessageSource}
            move={ownMessageMove}
          />
          <ConversationTimeline
            actions={actionFeedback?.actions ?? []}
            hasActiveTool={activeTool != null}
            hasOlderMessages={
              linkedWindow
                ? linkedWindowOlderCursor != null
                : start > 0 || (epoch !== undefined && olderCursor != null)
            }
            // A full linked window loses its cursor with messages still before it.
            olderMessagesDropped={
              linkedWindow &&
              ((props.linkedWindowStart ?? 0) > 0 ||
                (props.linkedWindowMessages?.length ?? 0) >=
                  MAX_LINKED_MESSAGE_PAGE_SIZE)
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
          <ConversationBackToLatest
            scrollRef={conversationScrollRef}
            onClick={handleBackToLatest}
            isMobile={isMobile}
          />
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
          defaultTypingIn={defaultTypingIn === 'card' ? 'card' : undefined}
          {...(onCommandExecuted === undefined ? {} : { onCommandExecuted })}
          {...(onCommandStarted === undefined ? {} : { onCommandStarted })}
        />
        {/* A pending restart shows a band too, but its session still runs. */}
        {!isEnded && actions?.startup === undefined ? (
          <>
            <ConversationStatusBand
              state={statusBandState}
              elapsedSeconds={session.elapsedSeconds}
              sessionId={session.id}
              activeTool={activeTool}
              backgroundTasks={backgroundTasks}
              restartPending={session.restartWhenIdle === true}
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
              {...composerProps}
              keyboardClosed={keyboard !== 'reply'}
              focusDraft={focusDraft}
              focusRequestId={composerFocusRequestId}
              onFocusRequestHandled={onComposerFocusRequestHandled}
              placeholder={
                session.pullRequest
                  ? `Message PR ${String(session.pullRequest.number)}`
                  : 'Message session'
              }
            />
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
