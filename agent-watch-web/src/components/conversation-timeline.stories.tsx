import type { Decorator, Meta, StoryObj } from '@storybook/react-vite'
import { Fragment, useRef } from 'react'

import type { AsyncAction } from '#async-action-feedback'
import { ConversationMessageRow } from '#components/conversation-message-row'
import { ConversationTimeline } from '#components/conversation-timeline'
import type { ChatItem, SessionActions } from '#types'

const sessionId = 'conversation-timeline-story'
const sessionTitle = 'Review the sample change'

const sessionActions: SessionActions = {
  message: true,
  answerQuestion: true,
  permission: { approve: true, reject: true },
  interrupt: true,
  openInTerminal: true,
  rewind: false,
}

const mergeFailure: AsyncAction = {
  id: 0,
  sessionId,
  sessionTitle,
  kind: 'merge',
  status: 'mergeFailed',
  pullRequestNumber: 7042,
  error: 'The base branch changed after the merge was confirmed.',
  createdAt: Date.parse('2034-03-19T10:20:00.000Z'),
}

const reviewActionFailure: AsyncAction = {
  id: 3,
  sessionId,
  sessionTitle,
  kind: 'review_document',
  status: 'reviewDocumentActionFailed',
  reviewDocumentAction: 'Update issue',
  error: 'The issue update could not be posted.',
  retryable: true,
  createdAt: Date.parse('2034-03-19T10:20:00.000Z'),
  completedAt: Date.parse('2034-03-19T10:21:00.000Z'),
}

const runningCommand: AsyncAction = {
  id: 4,
  sessionId,
  sessionTitle,
  kind: 'command',
  status: 'runningCommand',
  command: 'printf safe',
  createdAt: Date.parse('2034-03-19T10:20:00.000Z'),
}

const failedMessages: ChatItem[] = [
  {
    type: 'assistant' as const,
    text: 'The change is ready for review.',
    timestamp: '2034-03-19T10:18:00.000Z',
  },
  {
    type: 'assistant' as const,
    text: 'I am starting the merge.',
    timestamp: '2034-03-19T10:19:00.000Z',
  },
  {
    type: 'assistant' as const,
    text: 'Could you check the retry setting as well?',
    timestamp: '2034-03-19T10:22:00.000Z',
  },
  {
    type: 'assistant' as const,
    text: 'The retry setting is ready for review.',
    timestamp: '2034-03-19T10:23:00.000Z',
  },
]

const mergedActions: AsyncAction[] = [
  {
    id: 1,
    sessionId,
    sessionTitle,
    kind: 'merge',
    status: 'merged',
    pullRequestNumber: 7042,
    createdAt: new Date(2034, 2, 19, 12, 3).getTime(),
    completedAt: new Date(2034, 2, 19, 12, 3).getTime(),
  },
  {
    id: 2,
    sessionId,
    sessionTitle,
    kind: 'merge',
    status: 'merged',
    pullRequestNumber: 7043,
    createdAt: new Date(2034, 2, 19, 12, 31).getTime(),
    completedAt: new Date(2034, 2, 19, 12, 31).getTime(),
  },
]

const mergedMessages: ChatItem[] = [
  {
    type: 'user',
    text: 'Please make the retry limit configurable as well.',
    timestamp: new Date(2034, 2, 19, 12, 5).toISOString(),
  },
  {
    type: 'assistant',
    text: 'I made retry.limit configurable and opened a pull request.',
  },
  {
    type: 'user',
    text: 'Thanks. Check the failure log too.',
    timestamp: new Date(2034, 2, 19, 12, 34).toISOString(),
  },
  {
    type: 'assistant',
    text: 'I am checking the failure log now.',
  },
]

const descendantProposal: ChatItem = {
  type: 'proposal',
  seq: 7,
  title: 'Choose the validation window',
  summary: 'The child session is waiting for a decision.',
  options: [
    {
      label: 'Brief window',
      description: null,
      pros: [],
      cons: [],
      recommended: false,
    },
    {
      label: 'Extended window',
      description: null,
      pros: [],
      cons: [],
      recommended: true,
    },
  ],
  answer: null,
  resolved: false,
  resolution: null,
  comment: null,
  sourceSession: {
    id: 'child-session-validation',
    title: 'Validate the rollout',
  },
}

function ConversationTimelineStory({
  actions,
  gapCount = 0,
  gapLoading = false,
  gapLoadingCount = gapCount,
  isMobile,
  messages,
  trailingMessages = [],
}: {
  actions: readonly AsyncAction[]
  gapCount?: number
  gapLoading?: boolean
  gapLoadingCount?: number
  isMobile: boolean
  messages: readonly ChatItem[]
  trailingMessages?: readonly ChatItem[]
}) {
  const scrollRef = useRef<HTMLDivElement>(null)
  const messageRows = messages.map((message, index) => ({
    index,
    timestamp: 'timestamp' in message ? message.timestamp : undefined,
    element: (
      <Fragment key={`message-${String(index)}`}>
        <ConversationMessageRow
          actions={sessionActions}
          actionsReady
          isMobile={isMobile}
          message={message}
          pendingAction={null}
          openInTerminalStatus={null}
          onAction={() => Promise.resolve(true)}
          onOpenInTerminal={() => undefined}
          onSelectSession={() => undefined}
          sessionEngine="claude"
          sessionId={sessionId}
          now={new Date('2034-03-19T10:20:00.000Z')}
        />
      </Fragment>
    ),
  }))
  const trailingMessageElements = trailingMessages.map((message, index) => (
    <Fragment key={`trailing-message-${String(index)}`}>
      <ConversationMessageRow
        actions={sessionActions}
        actionsReady
        isMobile={isMobile}
        message={message}
        pendingAction={null}
        openInTerminalStatus={null}
        onAction={() => Promise.resolve(true)}
        onOpenInTerminal={() => undefined}
        onSelectSession={() => undefined}
        sessionEngine="claude"
        sessionId={sessionId}
        now={new Date('2034-03-19T10:20:00.000Z')}
      />
    </Fragment>
  ))

  return (
    <div
      className="conversation-pane"
      data-mobile={isMobile ? 'true' : undefined}
    >
      <ConversationTimeline
        actions={actions}
        hasActiveTool={false}
        hasOlderMessages={false}
        loading={false}
        loadingOlder={false}
        isMobile={isMobile}
        messageCount={messageRows.length}
        messages={messageRows}
        gapCount={gapCount}
        gapStart={messageRows.length + 1}
        gapLoading={gapLoading}
        gapLoadingCount={gapLoadingCount}
        onLoadNewer={() => undefined}
        onLoadOlder={() => undefined}
        onScroll={() => undefined}
        scrollRef={scrollRef}
        sessionId={sessionId}
        sessionTitle={sessionTitle}
        trailingMessages={trailingMessageElements}
      />
    </div>
  )
}

const meta = {
  title: 'Conversation/Timeline',
  component: ConversationTimelineStory,
  args: {
    actions: [mergeFailure],
    isMobile: false,
    messages: failedMessages,
  },
  decorators: [
    (Story) => (
      <div style={{ width: '100%', height: '900px', display: 'flex' }}>
        <Story />
      </div>
    ),
  ],
} satisfies Meta<typeof ConversationTimelineStory>

export default meta
type Story = StoryObj<typeof meta>

const iPhoneViewportDecorator: Decorator = (Story) => (
  <div
    className="story-mobile-layout"
    data-layout="mobile"
    style={{ width: 'min(390px, 100%)', height: '844px', display: 'flex' }}
  >
    <Story />
  </div>
)

export const DesktopConversationShowsTheFailedMergeAtItsStartPosition: Story = {
  name: 'The failed merge stays before messages that arrive later',
}

export const IPhoneConversationShowsTheFailedMergeAtItsStartPosition: Story = {
  name: 'The iPhone conversation keeps later messages below the failed merge',
  args: { isMobile: true },
  decorators: [iPhoneViewportDecorator],
}

export const DesktopConversationShowsTheFailedReviewActionAtItsStartPosition: Story =
  {
    name: 'The failed issue update stays beside its starting messages',
    args: { actions: [reviewActionFailure] },
  }

export const IPhoneConversationShowsTheFailedReviewActionAtItsStartPosition: Story =
  {
    name: 'The iPhone conversation keeps the failed issue update above later messages',
    args: { isMobile: true, actions: [reviewActionFailure] },
    decorators: [iPhoneViewportDecorator],
  }

export const DesktopConversationShowsTheRunningCommandAtItsStartPosition: Story =
  {
    name: 'The running command stays beside its starting messages with its start time',
    args: { actions: [runningCommand] },
  }

export const ConversationShowsAChildCardAfterItsTimelineActions: Story = {
  name: 'A child proposal follows the parent timeline actions',
  args: {
    actions: [mergeFailure],
    messages: failedMessages,
    trailingMessages: [descendantProposal],
  },
}

export const IPhoneConversationShowsTheRunningCommandAtItsStartPosition: Story =
  {
    name: 'The iPhone conversation keeps the running command above later messages',
    args: { isMobile: true, actions: [runningCommand] },
    decorators: [iPhoneViewportDecorator],
  }

export const DesktopConversationShowsMergedResultsAtTheirStartPositions: Story =
  {
    name: 'Merged results stay between the messages that surround them',
    args: { actions: mergedActions, messages: mergedMessages },
  }

export const IPhoneConversationShowsMergedResultsAtTheirStartPositions: Story =
  {
    name: 'The iPhone conversation keeps later messages below merged results',
    args: { actions: mergedActions, isMobile: true, messages: mergedMessages },
    decorators: [iPhoneViewportDecorator],
  }

export const DesktopConversationShowsMessagesNotLoadedInTheGap: Story = {
  name: 'The conversation marks messages that are missing from the gap',
  args: { gapCount: 34 },
}

export const DesktopConversationShowsTheGapLoading: Story = {
  name: 'The conversation shows the current page count while loading the gap',
  args: { gapCount: 101, gapLoading: true, gapLoadingCount: 100 },
}

export const IPhoneConversationShowsMessagesNotLoadedInTheGap: Story = {
  name: 'The iPhone conversation marks messages missing from the gap',
  args: { gapCount: 34, isMobile: true },
  decorators: [iPhoneViewportDecorator],
}

export const IPhoneConversationShowsTheGapLoading: Story = {
  name: 'The iPhone conversation shows the current page count while loading',
  args: {
    gapCount: 101,
    gapLoading: true,
    gapLoadingCount: 100,
    isMobile: true,
  },
  decorators: [iPhoneViewportDecorator],
}
