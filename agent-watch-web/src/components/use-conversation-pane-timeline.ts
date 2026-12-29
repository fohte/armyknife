import { useMemo } from 'react'

import { createConversationTimelineGroups } from '#components/conversation-pane-timeline-messages'
import type { ConversationPaneViewProps } from '#components/conversation-pane-view-props'
import { getConversationStatusBandState } from '#components/conversation-status-band-state'
import { useConversationPaneMessagePages } from '#components/use-conversation-pane-message-elements'

type UseConversationPaneTimelineOptions = {
  viewProps: ConversationPaneViewProps
  resume: () => Promise<boolean>
  isEnded: boolean
  isSessionResuming: boolean
  openInTerminal: () => void
  now: Date
  mobileMessageActionsIndex: number | null
  onMobileMessageTap: (index: number | null) => void
  onRewind: NonNullable<ConversationPaneViewProps['onRewind']>
  questionKeyboardActive: boolean
}

export function useConversationPaneTimeline({
  viewProps,
  resume,
  isEnded,
  isSessionResuming,
  openInTerminal,
  now,
  mobileMessageActionsIndex,
  onMobileMessageTap,
  onRewind,
  questionKeyboardActive,
}: UseConversationPaneTimelineOptions) {
  const {
    session,
    messages,
    newerMessages = [],
    newerMessageImageSources,
    newerStart = 0,
    latestStart = 0,
    linkedWindowMessages = [],
    linkedWindowStart = 0,
    linkedWindowMessageImageSources,
    linkedWindow = false,
    messageImageSources,
    start = 0,
    backgroundTasks = [],
    reviewDocumentSummaries,
    actions: sessionActions,
    actionsReady = true,
    isMobile = false,
    pendingPermissionActions = {},
    openInTerminalStatus = null,
    onAction,
    onCommandExecuted,
    onCommandStarted,
    onRefresh = () => Promise.resolve(),
    onSelectSession,
    pendingDescendantCards = [],
  } = viewProps
  const hiddenPendingCardKeys = useMemo(
    () =>
      pendingDescendantCards
        .filter((card) => card.own === true)
        .map(({ item }) => `${item.type}:${String(item.seq)}`),
    [pendingDescendantCards],
  )
  const messagePages = useConversationPaneMessagePages({
    sessionId: session.id,
    sessionTitle: session.title,
    onResume: resume,
    onRefresh,
    questionKeyboardActive,
    sessionCategory: session.category,
    isTurnRunning: session.activityStatus === 'working',
    compactingStartedAt: session.compactingStartedAt,
    sessionEngine: session.engine,
    actions: sessionActions,
    actionsReady,
    isMobile,
    isSessionResuming,
    onAction,
    ...(onCommandExecuted === undefined ? {} : { onCommandExecuted }),
    ...(onCommandStarted === undefined ? {} : { onCommandStarted }),
    onOpenInTerminal: openInTerminal,
    openInTerminalStatus,
    onSelectSession,
    onRewind,
    pendingActions: pendingPermissionActions,
    hiddenPendingCardKeys,
    now,
    isSessionEnded: isEnded && !isSessionResuming,
    conversation: {
      messages,
      start,
      ...(messageImageSources === undefined ? {} : { messageImageSources }),
    },
    newer: {
      messages: newerMessages,
      start: newerStart,
      ...(newerMessageImageSources === undefined
        ? {}
        : { messageImageSources: newerMessageImageSources }),
    },
    linkedWindow: {
      messages: linkedWindowMessages,
      start: linkedWindowStart,
      ...(linkedWindowMessageImageSources === undefined
        ? {}
        : { messageImageSources: linkedWindowMessageImageSources }),
    },
    messageActionsOpenAt: mobileMessageActionsIndex,
    onMobileMessageTap,
  })
  const { activeTool, conversationMessageCount } = messagePages.conversation
  const timelineGroups = createConversationTimelineGroups({
    conversation: messagePages.conversation,
    newer: messagePages.newer,
    linkedWindow: messagePages.linkedWindow,
    conversationStart: start,
    linkedWindowActive: linkedWindow,
    newerStart,
    newerCount: newerMessages.length,
    latestStart,
  })
  const visibleMessageCount = linkedWindow
    ? messagePages.linkedWindow.conversationMessageCount +
      messagePages.newer.conversationMessageCount +
      conversationMessageCount
    : conversationMessageCount
  const statusBandState = getConversationStatusBandState({
    session,
    messages,
    backgroundTasks,
    ...(activeTool === undefined ? {} : { activeTool }),
    reviewDocumentSummaries: reviewDocumentSummaries ?? null,
  })
  return {
    activeTool,
    conversationMessageCount: visibleMessageCount,
    conversationTimelineMessages: timelineGroups.conversation,
    newerGapCount: timelineGroups.gapCount,
    newerTimelineMessages: timelineGroups.newer,
    statusBandState,
  }
}
