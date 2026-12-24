import { type ReactNode, type Ref, useRef } from 'react'

import { cardMessageId, type CardType } from '#card-references'
import {
  findInboxItemContent,
  type InboxItemContent,
} from '#components/inbox-item-content'
import { InboxItemMerge } from '#components/inbox-item-merge'
import {
  InboxItemPaneView,
  type InboxItemPaneViewProps,
} from '#components/inbox-item-pane-view'
import { MarkdownSessionLinksProvider } from '#components/markdown-message'
import { MessageComposer } from '#components/message-composer'
import {
  sessionLifecycleOptions,
  useConversationLifecycleBand,
} from '#components/use-conversation-lifecycle-band'
import { useConversationPaneSession } from '#components/use-conversation-pane-session'
import { useSessionReplyComposer } from '#components/use-session-reply-composer'
import { webUiTabId } from '#components/web-ui-tab-id'
import type { InboxItem } from '#inbox-items'
import {
  findSessionPullRequest,
  pullRequestIdentity,
} from '#pull-request-merge-action'
import { useSessionLinkTargets } from '#session-link-targets'
import type { SessionOperation } from '#session-operations'
import type { Session } from '#types'

export type InboxItemPaneProps = {
  item: InboxItem
  sessions: readonly Session[]
  position: InboxItemPaneViewProps['position']
  onPrevious?: (() => void) | undefined
  onNext?: (() => void) | undefined
  onBack?: InboxItemPaneViewProps['onBack']
  // A merge was started from this screen for the shown item.
  onMergeStart: () => void
  notice?: ReactNode
  refreshKey: number
  titleRef?: Ref<HTMLHeadingElement>
  composerFocusRequestId?: number | null
  onComposerFocusRequestHandled?: (requestId: number) => void
  onOpenSessionTab: (sessionId: string, tabId: string) => void
  onSelectSession: (id: string) => void
  onSelectMessage?: (sessionId: string, messageId: string) => void
  onClose?: (() => void) | undefined
  onOptimisticSessionOperation?:
    ((operation: SessionOperation) => void) | undefined
}

// One thing a session waits for, with what it takes to answer it. The caller
// keys this by session, so that the items of one session share its conversation
// and its reply box.
export function InboxItemPane({
  item,
  sessions,
  position,
  onPrevious,
  onNext,
  onBack,
  onMergeStart,
  notice,
  refreshKey,
  titleRef,
  composerFocusRequestId = null,
  onComposerFocusRequestHandled = () => undefined,
  onOpenSessionTab,
  onSelectSession,
  onSelectMessage,
  onClose,
  onOptimisticSessionOperation,
}: InboxItemPaneProps) {
  const { session } = item
  const isMobile = onBack !== undefined
  const sessionLinkTargets = useSessionLinkTargets(sessions)
  const {
    actions,
    actionsReady,
    actionsSettled,
    clearErrors,
    conversation,
    displayedConversation,
    error,
    interruptPending,
    loading,
    onAction,
    onCommandExecuted,
    onCommandStarted,
    onOpenInTerminal,
    openInTerminalStatus,
    operationError,
    pendingPermissionActions,
    retryResume,
    isRetryingResume,
  } = useConversationPaneSession({
    session,
    refreshKey,
    onOptimisticSessionOperation,
    errorScope: item.key,
  })
  const { lifecycleBand, onLifecycleAction, openInTerminal } =
    useConversationLifecycleBand({
      ...sessionLifecycleOptions(session, actions ?? null),
      sessionRefreshKey: refreshKey,
      isResuming: false,
      isMobile,
      retryPending: isRetryingResume,
      onAction,
      onOpenInTerminal,
      onRetryStuckResume: retryResume,
      onClose,
    })
  const {
    storageAvailable,
    attachmentError,
    isFileDragActive,
    dragHandlers,
    composerProps,
  } = useSessionReplyComposer({
    session,
    actions,
    actionsSettled,
    skills: conversation.skills,
    isMobile,
    externalSending: false,
    interruptPending,
    onAction: onLifecycleAction,
    onClearError: clearErrors,
  })

  const found = findInboxItemContent(
    {
      ...displayedConversation,
      // The server's cards, so that a card stays while its answer is sent.
      ...(conversation.pendingDescendantCards === undefined
        ? {}
        : { pendingDescendantCards: conversation.pendingDescendantCards }),
    },
    item.waiting,
  )
  // What was last shown for the item: an answered card leaves the conversation
  // before the item leaves the list, and an item that left the list must not
  // change while it is being read.
  const shownRef = useRef<{ key: string; content: InboxItemContent } | null>(
    null,
  )
  const shown =
    shownRef.current?.key === item.key ? shownRef.current.content : null
  const content: InboxItemContent =
    position === null &&
    shown !== null &&
    (shown.card !== null || shown.latestReply !== null)
      ? shown
      : { ...found, card: found.card ?? shown?.card ?? null }
  shownRef.current = { key: item.key, content }

  // An item that left the list keeps an old session, so its pull request is
  // looked up in the current one.
  const currentSession = sessions.find(({ id }) => id === session.id)
  const pullRequest =
    currentSession === undefined || item.pullRequest === undefined
      ? undefined
      : findSessionPullRequest(
          currentSession,
          pullRequestIdentity(item.pullRequest, session.repo),
        )

  const displayedError =
    attachmentError !== null && attachmentError !== ''
      ? attachmentError
      : (operationError ?? error)

  return (
    <MarkdownSessionLinksProvider
      sessions={sessionLinkTargets}
      isMobile={isMobile}
      onSelectSession={onSelectSession}
      {...(onSelectMessage === undefined
        ? {}
        : {
            onSelectMessage,
            onSelectCard: (
              cardSessionId: string,
              type: CardType,
              seq: number,
            ) => {
              onSelectMessage(cardSessionId, cardMessageId(type, seq))
            },
          })}
      webUis={session.webUis ?? []}
      onOpenWebUi={(webUi) => {
        onOpenSessionTab(session.id, webUiTabId(webUi))
      }}
    >
      <InboxItemPaneView
        item={item}
        position={position}
        onPrevious={onPrevious}
        onNext={onNext}
        onBack={onBack}
        notice={notice}
        onOpenConversation={() => {
          onOpenSessionTab(session.id, 'conversation')
        }}
        onOpenReview={(tabId) => {
          onOpenSessionTab(session.id, tabId)
        }}
        content={content}
        merge={
          currentSession === undefined || pullRequest === undefined ? null : (
            <InboxItemMerge
              key={item.key}
              session={currentSession}
              pullRequest={pullRequest}
              isMobile={isMobile}
              onMergeStart={onMergeStart}
            />
          )
        }
        loading={loading && displayedConversation.messages.length === 0}
        cardProps={{
          actions,
          actionsReady,
          openInTerminalStatus,
          onAction,
          onOpenInTerminal: openInTerminal,
          onSelectSession,
          onCommandExecuted,
          onCommandStarted,
        }}
        pendingPermissionActions={pendingPermissionActions}
        {...(titleRef === undefined ? {} : { titleRef })}
        fileDropActive={isFileDragActive}
        dragHandlers={dragHandlers}
        footer={
          <>
            {lifecycleBand ?? (
              <>
                {storageAvailable ? null : (
                  <p className="conversation-error" role="status">
                    Browser storage is unavailable. Drafts may not survive a
                    page reload.
                  </p>
                )}
                <MessageComposer
                  {...composerProps}
                  focusRequestId={composerFocusRequestId}
                  onFocusRequestHandled={onComposerFocusRequestHandled}
                  placeholder="Reply to this session"
                  messageMovesAvailable={false}
                />
              </>
            )}
            {displayedError === null || displayedError === '' ? null : (
              <p className="conversation-error" role="alert">
                {displayedError}
              </p>
            )}
          </>
        }
      />
    </MarkdownSessionLinksProvider>
  )
}
