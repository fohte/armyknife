import { type ReactNode, type Ref, useLayoutEffect, useRef } from 'react'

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
import type { SettledWord } from '#components/settled-outcome'
import {
  sessionLifecycleOptions,
  useConversationLifecycleBand,
} from '#components/use-conversation-lifecycle-band'
import { useConversationPaneSession } from '#components/use-conversation-pane-session'
import { useSessionReplyComposer } from '#components/use-session-reply-composer'
import { useSettledOutcome } from '#components/use-settled-outcome'
import { webUiTabId } from '#components/web-ui-tab-id'
import type { InboxItem } from '#inbox-items'
import { findItemPullRequest } from '#pull-request-merge-action'
import { useSessionLinkTargets } from '#session-link-targets'
import type { SessionOperation } from '#session-operations'
import type { Session } from '#types'

export type InboxItemPaneProps = {
  item: InboxItem
  sessions: readonly Session[]
  position: InboxItemPaneViewProps['position']
  // Nothing is left to do for the item, which is still shown.
  settled?: boolean
  // Reports the word for how a settled item ended, which the list cannot tell
  // by itself.
  onSettledWordChange?: (
    settled: { key: string; word: SettledWord } | null,
  ) => void
  onPrevious?: (() => void) | undefined
  onNext?: (() => void) | undefined
  onBack?: InboxItemPaneViewProps['onBack']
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
  settled = false,
  onSettledWordChange,
  onPrevious,
  onNext,
  onBack,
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
  const lifecycle = sessionLifecycleOptions(session, actions ?? null)
  // A pending restart shows a band too, but its session still runs.
  const isRunning = !lifecycle.isEnded && lifecycle.startup === undefined
  const { lifecycleBand, onLifecycleAction, openInTerminal } =
    useConversationLifecycleBand({
      ...lifecycle,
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

  const outcome = useSettledOutcome({
    item,
    settled,
    sessions,
    card: content.card?.message,
    messages: displayedConversation.messages,
    settledPermissions: conversation.settledPermissions,
  })
  const settledWord = outcome?.word
  useLayoutEffect(() => {
    onSettledWordChange?.(
      settledWord === undefined ? null : { key: item.key, word: settledWord },
    )
  }, [item.key, onSettledWordChange, settledWord])

  const current = findItemPullRequest(sessions, item)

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
        settled={outcome}
        merge={
          current === undefined ? null : (
            <InboxItemMerge
              key={item.key}
              session={current.session}
              pullRequest={current.pullRequest}
              isMobile={isMobile}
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
        restartBand={isRunning ? lifecycleBand : null}
        footer={
          <>
            {isRunning ? (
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
            ) : (
              lifecycleBand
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
