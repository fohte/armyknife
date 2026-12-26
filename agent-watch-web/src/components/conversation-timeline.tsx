import '#components/conversation-pane.css'
import '#components/conversation-pane-view.css'

import { Button } from '@fohte/ui/button'
import { LoaderCircle } from 'lucide-react'
import type { KeyboardEvent, ReactNode, Ref } from 'react'
import { useEffect, useRef } from 'react'

import type { AsyncAction } from '#async-action-feedback'
import { isAsyncActionRunningStatus } from '#async-action-model'
import type {
  CommandOutputRefresh,
  CommandOutputStart,
} from '#components/command-result-message'
import { parseMessageTimestamp } from '#components/conversation-message-timeline'
import { userScrollKeys } from '#components/conversation-user-scroll'
import { MarkdownCommandContextProvider } from '#components/markdown-command-context'
import {
  type ConversationActionHandlers,
  renderConversationAsyncActionItem,
} from '#components/render-conversation-async-action-items'

type ConversationTimelineMessage = {
  element: ReactNode
  index?: number
  timestamp?: string | undefined
}

type ConversationTimelineProps = {
  actions: readonly AsyncAction[]
  actionHandlers?: ConversationActionHandlers
  hasActiveTool: boolean
  hasOlderMessages: boolean
  // Messages before the first one are gone from the page and cannot be asked
  // for, so `hasOlderMessages` does not count them.
  olderMessagesDropped?: boolean
  loading: boolean
  loadingOlder: boolean
  isMobile?: boolean
  messageCount: number
  messages: readonly ConversationTimelineMessage[]
  newerMessages?: readonly ConversationTimelineMessage[]
  gapCount?: number
  gapStart?: number
  gapLoading?: boolean
  gapLoadingCount?: number
  onLoadNewer?: () => void
  onCommandExecuted?: CommandOutputRefresh
  onCommandStarted?: CommandOutputStart
  onLoadOlder: () => void
  onScroll: () => void
  onUserScroll?: () => void
  scrollRef: Ref<HTMLDivElement>
  sessionId: string
  sessionTitle: string
}

export function ConversationTimeline({
  actions,
  actionHandlers,
  hasActiveTool,
  hasOlderMessages,
  olderMessagesDropped = false,
  loading,
  loadingOlder,
  isMobile = false,
  messageCount,
  messages,
  newerMessages = [],
  gapCount = 0,
  gapStart = 0,
  gapLoading = false,
  gapLoadingCount = gapCount,
  onLoadNewer = () => undefined,
  onCommandExecuted,
  onCommandStarted,
  onLoadOlder,
  onScroll,
  onUserScroll = () => undefined,
  scrollRef,
  sessionId,
  sessionTitle,
}: ConversationTimelineProps) {
  const gapRef = useRef<HTMLDivElement | null>(null)
  useEffect(() => {
    const gap = gapRef.current
    const scrollRoot = gap?.closest('.conversation-scroll')
    if (
      gap === null ||
      scrollRoot === null ||
      scrollRoot === undefined ||
      typeof IntersectionObserver === 'undefined'
    )
      return
    const observer = new IntersectionObserver(
      (entries) => {
        if (entries.some((entry) => entry.isIntersecting)) onLoadNewer()
      },
      { root: scrollRoot, rootMargin: '120px 0px' },
    )
    observer.observe(gap)
    return () => {
      observer.disconnect()
    }
  }, [gapCount, onLoadNewer])
  const positionOf = (action: AsyncAction) =>
    action.positionedAt ?? action.createdAt
  const pendingActions = actions
    .filter(
      (action) =>
        action.sessionId === sessionId &&
        action.kind !== 'until_done' &&
        action.kind !== 'session_task' &&
        // The message itself shows what happens to it.
        action.kind !== 'send_held_message' &&
        action.kind !== 'cancel_held_message' &&
        // The result of a command reaches the conversation as a message, which
        // takes the place of the line, unless there is no result to deliver.
        (action.kind !== 'command' ||
          action.error !== undefined ||
          action.undelivered === true ||
          isAsyncActionRunningStatus(action.status)),
    )
    .toSorted(
      (left, right) =>
        positionOf(left) - positionOf(right) ||
        left.createdAt - right.createdAt ||
        left.id - right.id,
    )
  // Removes the leading actions that are due and returns their lines.
  const takeActions = (isDue: (position: number) => boolean) => {
    const end = pendingActions.findIndex((action) => !isDue(positionOf(action)))
    return pendingActions
      .splice(0, end === -1 ? pendingActions.length : end)
      .map((action) =>
        renderConversationAsyncActionItem({
          action,
          handlers: actionHandlers,
        }),
      )
  }
  const handleScroll = () => {
    onScroll()
    const gap = gapRef.current
    const scrollRoot = gap?.closest('.conversation-scroll')
    if (
      gapCount > 0 &&
      gap !== null &&
      scrollRoot !== null &&
      scrollRoot !== undefined &&
      gap.getBoundingClientRect().top <=
        scrollRoot.getBoundingClientRect().bottom + 120
    ) {
      onLoadNewer()
    }
  }
  const handleUserScrollKeyDown = (event: KeyboardEvent<HTMLDivElement>) => {
    if (
      event.target === event.currentTarget &&
      userScrollKeys.includes(event.key)
    ) {
      onUserScroll()
    }
  }
  const elements: ReactNode[] = []
  const allMessages = [...messages, ...newerMessages].toSorted(
    (left, right) => (left.index ?? 0) - (right.index ?? 0),
  )
  let gapInserted = false
  const gapElement = (
    <div
      className="conversation-message-gap"
      key="conversation-message-gap"
      ref={gapRef}
      role="status"
      aria-live="polite"
    >
      <div className="conversation-message-gap-copy">
        {gapLoading ? (
          <>
            <LoaderCircle
              aria-hidden="true"
              className="conversation-message-gap-spinner"
              size={14}
            />
            <span>
              Loading {String(gapLoadingCount)} message
              {gapLoadingCount === 1 ? '' : 's'}…
            </span>
          </>
        ) : (
          <>
            <span className="conversation-message-gap-count">
              {String(gapCount)} message{gapCount === 1 ? '' : 's'} not loaded
            </span>
            <span className="conversation-message-gap-hint">
              {' · they load when you scroll here'}
            </span>
          </>
        )}
      </div>
      <div className="conversation-message-gap-placeholder" aria-hidden="true">
        <span className="conversation-message-gap-user-placeholder" />
        <div className="conversation-message-gap-assistant-placeholder">
          <span />
          <span />
        </div>
      </div>
    </div>
  )
  const oldestTime = allMessages
    .map((message) => parseMessageTimestamp(message.timestamp))
    .find((time) => time !== undefined)
  if (oldestTime !== undefined) {
    const olderActions = takeActions((position) => position < oldestTime)
    // Actions older than the loaded range wait until their page is loaded.
    if (!hasOlderMessages) elements.push(...olderActions)
  }
  for (const message of allMessages) {
    if (
      gapCount > 0 &&
      !gapInserted &&
      message.index !== undefined &&
      message.index >= gapStart
    ) {
      elements.push(gapElement)
      gapInserted = true
    }
    const time = parseMessageTimestamp(message.timestamp)
    if (time !== undefined) {
      elements.push(...takeActions((position) => position <= time))
    }
    if (gapCount > 0 && !gapInserted && message.index === undefined) {
      elements.push(gapElement)
      gapInserted = true
    }
    elements.push(message.element)
  }
  if (gapCount > 0 && !gapInserted) elements.push(gapElement)
  elements.push(...takeActions(() => true))

  return (
    <div
      ref={scrollRef}
      className="conversation-scroll"
      aria-live="polite"
      aria-label="Conversation messages"
      role="region"
      tabIndex={isMobile ? undefined : 0}
      onScroll={handleScroll}
      onWheel={onUserScroll}
      onTouchMove={onUserScroll}
      onKeyDown={handleUserScrollKeyDown}
    >
      {hasOlderMessages ? (
        <Button
          className="conversation-load-older"
          type="button"
          variant="plain"
          disabled={loadingOlder}
          onClick={onLoadOlder}
        >
          {loadingOlder ? 'Loading older messages…' : 'Load older messages'}
        </Button>
      ) : null}
      {loading && messageCount === 0 ? (
        <p className="conversation-status">Loading conversation…</p>
      ) : null}
      {!loading && messageCount === 0 && !hasActiveTool ? (
        <p className="conversation-status">No messages yet.</p>
      ) : null}
      {!loading &&
      !hasOlderMessages &&
      !olderMessagesDropped &&
      messageCount > 0 ? (
        <p className="conversation-session-start">Start of session</p>
      ) : null}
      <MarkdownCommandContextProvider
        sessionId={sessionId}
        sessionTitle={sessionTitle}
        {...(onCommandExecuted === undefined ? {} : { onCommandExecuted })}
        {...(onCommandStarted === undefined ? {} : { onCommandStarted })}
      >
        {elements}
      </MarkdownCommandContextProvider>
    </div>
  )
}
