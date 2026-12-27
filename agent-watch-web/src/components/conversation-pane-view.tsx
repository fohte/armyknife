import '#components/conversation-pane.css'
import '#components/conversation-pane-view.css'
import '#components/conversation-merge-band-slot.css'
import '#components/conversation-keyboard.css'
import '#components/conversation-reading.css'

import { useCallback, useEffect, useMemo, useRef, useState } from 'react'

import {
  useHasFailedAsyncAction,
  useOptionalAsyncActionFeedback,
} from '#async-action-feedback'
import { ConversationBackToLatest } from '#components/conversation-back-to-latest'
import { ConversationLinkMissingNotice } from '#components/conversation-link-missing-notice'
import { ConversationOwnMessageOverlays } from '#components/conversation-own-message-overlays'
import { ConversationPaneFooter } from '#components/conversation-pane-footer'
import { ConversationPaneHeader } from '#components/conversation-pane-header'
import type { ConversationPaneViewProps } from '#components/conversation-pane-view-props'
import { ConversationSelectionReply } from '#components/conversation-selection-reply'
import { ConversationTimeline } from '#components/conversation-timeline'
import { FileDropIndicator } from '#components/file-drop-indicator'
import { PinnableSessionInfoColumn } from '#components/pinnable-session-info-column'
import { scrollToConversationStatusCard } from '#components/scroll-to-conversation-status-card'
import { SessionInfoSheet } from '#components/session-info-sheet'
import {
  SessionLinkElapsedSecondsContext,
  useSessionElapsedSecondsById,
} from '#components/session-link-elapsed-seconds'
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
import { useConversationReading } from '#components/use-conversation-reading'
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
    linkedMessageMissing = false,
    onDismissLinkedMessageMissing = () => undefined,
    linkedMessageLookupFailed = false,
    start = 0,
    epoch,
    olderCursor,
    loadingOlder = false,
    skills = [],
    actions,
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
    starredSessionReplied = false,
    onLater,
    onClose,
    onRestartSession,
    isToday = false,
    onToggleToday,
    onRetryStuckResume = () => Promise.resolve(false),
    retryPending = false,
    sessionRefreshKey = 0,
    workTypes = [],
    workTypeStatus = null,
    skillModifiedAt = null,
    workTypePending = false,
    onSelectWorkType,
    defaultTypingIn,
    defaultReading = false,
  } = props
  const actionFeedback = useOptionalAsyncActionFeedback()
  const activityFailed = useHasFailedAsyncAction()
  const [mergeBandTarget, setMergeBandTarget] = useState<HTMLDivElement | null>(
    null,
  )
  const [mergeConfirmationOpen, setMergeConfirmationOpen] = useState(false)
  const [pendingCardsOpen, setPendingCardsOpen] = useState(false)
  const {
    activeIndex: mobileMessageActionsIndex,
    toggle: toggleMobileMessageActions,
  } = useMobileMessageActions(isMobile)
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
    handleBackToLatest,
    moveDownToLatest,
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
  useBackToLatestKeyboard({
    isConversationTabActive: activeSessionTabId === 'conversation',
    isMobile,
    linkedWindow,
    scrollRef: conversationScrollRef,
    linkOpening: props.ownMessageSource?.linkOpening === true,
    isMovePending: ownMessageMove.isPending,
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
      statusBandState?.kind === 'permission' ||
        statusBandState?.kind === 'plan',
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
  const { subscribeHide } = useConversationReading({
    paneRef,
    scrollRef: conversationScrollRef,
    isMobile,
    pinned:
      (displayedError !== null && displayedError !== '') ||
      activeSessionTabId !== 'conversation' ||
      (props.requestedCardKey ?? null) !== null,
    keyboard,
    sessionId: session.id,
    subscribeMoves: ownMessageMove.subscribeMoves,
    defaultReading,
  })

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
        starredSessionReplied={starredSessionReplied}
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
          <ConversationOwnMessageOverlays
            scrollRef={conversationScrollRef}
            bandHidden={keyboard !== null}
            viewProps={props}
            move={ownMessageMove}
            moveDownToLatest={moveDownToLatest}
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

        <ConversationPaneFooter
          viewProps={props}
          keyboard={keyboard}
          mergeBandRef={setMergeBandTarget}
          lifecycleBand={lifecycleBand}
          subscribeHide={subscribeHide}
          onPendingCardsOpenChange={setPendingCardsOpen}
          onSelectSession={selectLinkedSession}
          isEnded={isEnded}
          statusBandState={statusBandState}
          activeTool={activeTool}
          onReturnToCard={returnToRequestCard}
          storageAvailable={storageAvailable}
          composerProps={composerProps}
          focusDraft={focusDraft}
          displayedError={displayedError}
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
