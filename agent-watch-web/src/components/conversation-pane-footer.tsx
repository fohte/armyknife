import type { ComponentProps, ReactNode, Ref } from 'react'

import { useAgentUsageContext } from '#components/agent-usage-context'
import type { ConversationPaneViewProps } from '#components/conversation-pane-view-props'
import { ConversationStatusBand } from '#components/conversation-status-band'
import { MessageComposer } from '#components/message-composer'
import { PendingCards } from '#components/pending-cards'
import { SessionUsageRow } from '#components/session-usage-row'
import { useListedPendingItems } from '#components/use-listed-pending-items'
import type { useSessionReplyComposer } from '#components/use-session-reply-composer'

type StatusBandProps = ComponentProps<typeof ConversationStatusBand>

type ConversationPaneFooterProps = {
  viewProps: ConversationPaneViewProps
  keyboard: 'reply' | 'card' | null
  mergeBandRef: Ref<HTMLDivElement>
  lifecycleBand: ReactNode
  subscribeHide: (close: () => void) => () => void
  onPendingCardsOpenChange: (open: boolean) => void
  onSelectSession: (id: string) => void
  isEnded: boolean
  statusBandState: StatusBandProps['state']
  activeTool: StatusBandProps['activeTool']
  onReturnToCard: () => void
  storageAvailable: boolean
  composerProps: ReturnType<typeof useSessionReplyComposer>['composerProps']
  focusDraft: string | null
  displayedError: string | null
}

// Everything below the conversation. A fragment, as the keyboard styles reach
// each of these as a child of the pane body.
export function ConversationPaneFooter({
  viewProps,
  keyboard,
  mergeBandRef,
  lifecycleBand,
  subscribeHide,
  onPendingCardsOpenChange,
  onSelectSession,
  isEnded,
  statusBandState,
  activeTool,
  onReturnToCard,
  storageAvailable,
  composerProps,
  focusDraft,
  displayedError,
}: ConversationPaneFooterProps) {
  const {
    session,
    sessions = [],
    actions,
    actionsReady = true,
    backgroundTasks = [],
    isMobile = false,
    onAction,
    onCommandExecuted,
    onCommandStarted,
    onOpenSessionTab,
    onReviewInCrit,
    onOpenDrafts,
    composerFocusRequestId = null,
    onComposerFocusRequestHandled = () => undefined,
    workTypeStatus = null,
    skillModifiedAt = null,
    defaultTypingIn,
  } = viewProps
  const { usage } = useAgentUsageContext()
  const sessionUsage =
    usage?.sessions.find((entry) => entry.sessionId === session.id) ?? null
  const pendingSource = {
    session,
    sessions,
    cards: viewProps.pendingDescendantCards ?? [],
    ...(viewProps.pendingCardOperationKeys === undefined
      ? {}
      : { pendingCardOperationKeys: viewProps.pendingCardOperationKeys }),
    hiddenReviews: isEnded || actions?.startup === 'stuck',
  }
  const hasPendingLine = useListedPendingItems(pendingSource).listed.length > 0
  // A pending restart shows a lifecycle band too, but its session still runs.
  const showsBand = !isEnded && actions?.startup === undefined
  // On the phone, the waiting line replaces these bands to save height, even
  // though their detail (running tool, reason, task counts) is then not shown.
  const lineCanReplaceBand = isMobile && showsBand && hasPendingLine
  const lineShowsWorking =
    lineCanReplaceBand &&
    statusBandState?.kind === 'working' &&
    backgroundTasks.length === 0
  const lineReplacesBand =
    lineShowsWorking ||
    (lineCanReplaceBand &&
      (statusBandState?.kind === 'proposal' ||
        statusBandState?.kind === 'todo'))

  return (
    <>
      <div className="conversation-merge-band-slot" ref={mergeBandRef} />
      {lifecycleBand}
      <PendingCards
        // Each conversation opens with the line closed.
        key={session.id}
        {...pendingSource}
        showsWorking={lineShowsWorking}
        requestedKey={viewProps.requestedCardKey ?? null}
        {...(viewProps.onRequestedCardKeyHandled === undefined
          ? {}
          : { onRequestedKeyHandled: viewProps.onRequestedCardKeyHandled })}
        isMobile={isMobile}
        subscribeHide={subscribeHide}
        onOpenChange={onPendingCardsOpenChange}
        actions={actions}
        actionsReady={actionsReady}
        onAction={onAction}
        onSelectSession={onSelectSession}
        {...(onOpenSessionTab === undefined ? {} : { onOpenSessionTab })}
        defaultTypingIn={defaultTypingIn === 'card' ? 'card' : undefined}
        {...(onCommandExecuted === undefined ? {} : { onCommandExecuted })}
        {...(onCommandStarted === undefined ? {} : { onCommandStarted })}
      />
      {showsBand ? (
        <>
          {lineReplacesBand ? null : (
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
              onReturnToCard={onReturnToCard}
            />
          )}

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
    </>
  )
}
