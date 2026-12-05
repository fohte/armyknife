import { useMemo } from 'react'

import type { AsyncAction } from '#async-action-feedback'
import { createConversationTimelineGroups } from '#components/conversation-pane-timeline-messages'
import type { ConversationPaneViewProps } from '#components/conversation-pane-view-props'
import { getConversationStatusBandState } from '#components/conversation-status-band-state'
import { useConversationPaneMessagePages } from '#components/use-conversation-pane-message-elements'
import type { SessionLinkTarget } from '#types'

type UseConversationPaneTimelineOptions = {
  viewProps: ConversationPaneViewProps
  resume: () => Promise<boolean>
  isEnded: boolean
  isSessionResuming: boolean
  openInTerminal: () => void
  sessionLinkTargets: readonly SessionLinkTarget[]
  now: Date
  mobileMessageActionsIndex: number | null
  onMobileMessageTap: (index: number | null) => void
  onRewind: NonNullable<ConversationPaneViewProps['onRewind']>
  actions: readonly AsyncAction[]
}

export function useConversationPaneTimeline({
  viewProps,
  resume,
  isEnded,
  isSessionResuming,
  openInTerminal,
  sessionLinkTargets,
  now,
  mobileMessageActionsIndex,
  onMobileMessageTap,
  onRewind,
  actions,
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
    hasUnansweredProposal,
    backgroundTasks = [],
    editorReviewDocument,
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
  const descendantMessages = useMemo(
    () =>
      pendingDescendantCards.map(({ item, sessionId, sessionTitle }) => ({
        ...item,
        sourceSession: { id: sessionId, title: sessionTitle },
      })),
    [pendingDescendantCards],
  )
  const descendantMessageImageSources = useMemo(
    () =>
      Object.fromEntries(
        pendingDescendantCards.map(({ imageSources }, index) => [
          String(index),
          imageSources ?? {},
        ]),
      ),
    [pendingDescendantCards],
  )
  const messagePages = useConversationPaneMessagePages({
    sessionId: session.id,
    sessionTitle: session.title,
    onResume: resume,
    onRefresh,
    ...(hasUnansweredProposal === undefined ? {} : { hasUnansweredProposal }),
    sessionCategory: session.category,
    isCompacting: session.isCompacting === true,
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
    sessions: sessionLinkTargets,
    now,
    isSessionEnded: isEnded && !isSessionResuming,
    conversation: {
      messages,
      start,
      ...(messageImageSources === undefined ? {} : { messageImageSources }),
    },
    trailing: {
      messages: descendantMessages,
      start: 0,
      ...(pendingDescendantCards.length === 0
        ? {}
        : { messageImageSources: descendantMessageImageSources }),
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
  const {
    activeTool,
    conversationMessageCount,
    conversationMessageIndices,
    elements: conversationMessageElements,
    hasUnansweredProposal: hasPendingProposal,
  } = messagePages.conversation
  const timelineGroups = createConversationTimelineGroups({
    conversation: {
      elements: conversationMessageElements,
      conversationMessageIndices,
    },
    newer: messagePages.newer,
    linkedWindow: {
      elements: messagePages.linkedWindow.elements,
      conversationMessageIndices:
        messagePages.linkedWindow.conversationMessageIndices,
    },
    conversationStart: start,
    linkedWindowActive: linkedWindow,
    newerStart,
    newerCount: newerMessages.length,
    latestStart,
  })
  const timelineActions = actions.map((action) =>
    linkedWindow && action.timelineIndex !== undefined
      ? {
          ...action,
          timelineIndex: action.timelineIndex + latestStart - start,
        }
      : action,
  )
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
    editorReviewDocument: editorReviewDocument ?? null,
  })
  return {
    activeTool,
    conversationMessageCount: visibleMessageCount,
    conversationTimelineMessages: timelineGroups.conversation,
    hasUnansweredProposal: hasPendingProposal,
    newerGapCount: timelineGroups.gapCount,
    newerTimelineMessages: timelineGroups.newer,
    statusBandState,
    timelineActions,
    descendantTimelineMessages: messagePages.trailing.elements,
    timelineStart: linkedWindow ? linkedWindowStart : start,
  }
}
