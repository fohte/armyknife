import '#components/conversation-pane.css'
import '#components/conversation-pane-view.css'

import { Button } from '@fohte/ui/button'
import { LoaderCircle } from 'lucide-react'
import type { KeyboardEvent, ReactNode, Ref } from 'react'
import { useEffect, useRef } from 'react'

import { type AsyncAction, formatAsyncActionTime } from '#async-action-feedback'
import { AsyncActionItem } from '#components/async-action-item'
import type {
  CommandOutputRefresh,
  CommandOutputStart,
} from '#components/command-result-message'
import { MarkdownCommandContextProvider } from '#components/markdown-command-context'

type ConversationTimelineMessage = {
  element: ReactNode
  index?: number
}

type ConversationTimelineProps = {
  actions: readonly AsyncAction[]
  hasActiveTool: boolean
  hasOlderMessages: boolean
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
  onRetry?: (actionId: number) => void
  onScroll: () => void
  onUserScroll?: () => void
  scrollRef: Ref<HTMLDivElement>
  sessionId: string
  sessionTitle: string
  start: number
  trailingActions?: ReactNode
  trailingMessages?: readonly ReactNode[]
}

export function ConversationTimeline({
  actions,
  hasActiveTool,
  hasOlderMessages,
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
  onRetry,
  onScroll,
  onUserScroll = () => undefined,
  scrollRef,
  sessionId,
  sessionTitle,
  start,
  trailingActions,
  trailingMessages = [],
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
  const positionedActions = actions
    .filter(
      (action) =>
        action.sessionId === sessionId &&
        action.timelineIndex !== undefined &&
        action.timelineIndex >= start,
    )
    .toSorted(
      (left, right) =>
        (left.timelineIndex ?? 0) - (right.timelineIndex ?? 0) ||
        left.createdAt - right.createdAt ||
        left.id - right.id,
    )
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
      [
        'ArrowDown',
        'ArrowUp',
        'End',
        'Home',
        'PageDown',
        'PageUp',
        ' ',
      ].includes(event.key)
    ) {
      onUserScroll()
    }
  }
  const elements: ReactNode[] = []
  const renderPositionedAction = (action: AsyncAction) => (
    <AsyncActionItem
      action={action}
      form="line"
      key={action.id}
      {...(action.kind === 'command'
        ? { time: formatAsyncActionTime(action.createdAt) }
        : action.completedAt === undefined
          ? {}
          : { time: formatAsyncActionTime(action.completedAt) })}
      {...(onRetry === undefined
        ? {}
        : {
            onRetry: () => {
              onRetry(action.id)
            },
          })}
    />
  )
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
  let nextAction = 0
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
    while (
      nextAction < positionedActions.length &&
      message.index !== undefined &&
      (positionedActions[nextAction]?.timelineIndex ?? Infinity) <=
        message.index
    ) {
      const action = positionedActions[nextAction]
      if (action !== undefined) elements.push(renderPositionedAction(action))
      nextAction += 1
    }
    if (gapCount > 0 && !gapInserted && message.index === undefined) {
      elements.push(gapElement)
      gapInserted = true
    }
    elements.push(message.element)
  }
  if (gapCount > 0 && !gapInserted) elements.push(gapElement)
  while (nextAction < positionedActions.length) {
    const action = positionedActions[nextAction]
    if (action !== undefined) elements.push(renderPositionedAction(action))
    nextAction += 1
  }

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
      <MarkdownCommandContextProvider
        sessionId={sessionId}
        sessionTitle={sessionTitle}
        {...(onCommandExecuted === undefined ? {} : { onCommandExecuted })}
        {...(onCommandStarted === undefined ? {} : { onCommandStarted })}
      >
        {elements}
      </MarkdownCommandContextProvider>
      {trailingActions}
      {trailingMessages}
    </div>
  )
}
