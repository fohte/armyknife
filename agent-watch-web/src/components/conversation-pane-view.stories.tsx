import type { Decorator, Meta, StoryObj } from '@storybook/react-vite'
import type { ReactNode } from 'react'

import { ConversationPaneView } from '#components/conversation-pane-view'
import { MarkdownSessionLinksProvider } from '#components/markdown-message'
import {
  sampleTodo,
  sessionWaitingForCritReview,
} from '#components/pending-cards-fixtures.test'
import { pendingCardKey } from '#components/pending-cards-model'
import { SessionInfo } from '#components/session-info'
import { SessionInfoSheetSummary } from '#components/session-info-sheet-summary'
import { useSessionLinkTargets } from '#session-link-targets'
import type { ChatItem, Session, SessionActions } from '#types'

const session: Session = {
  id: 'sample-session',
  engine: 'claude',
  category: 'needs_action',
  isPaused: false,
  kind: 'Question',
  title: 'Add request retry handling',
  preview: 'Which retry policy should be used?',
  elapsedSeconds: 18,
  unread: true,
  task: {
    id: 'sample-task',
    number: 2048,
    title: 'Improve request reliability',
    priority: 1,
  },
  repo: 'example/service',
  project: 'service refresh',
  parent: { id: 'parent-session', title: 'Service reliability' },
  ancestorSessionIds: ['parent-session'],
  pullRequest: { number: 2049, state: 'Open' },
}

const runningSubagents = [
  {
    id: 'sample-background-task',
    description: 'Check the request retry flow',
    elapsedSeconds: 42,
    kind: 'subagent' as const,
    agentType: 'Explorer',
  },
]

function sessionInfo(isMobile: boolean) {
  return (
    <SessionInfo
      isMobile={isMobile}
      sessionId={session.id}
      pullRequests={[]}
      repo="example/service"
      onPullRequestListTarget={() => undefined}
      backgroundTasks={runningSubagents}
      tasks={[]}
      primaryTaskId={null}
      tree={null}
    />
  )
}

const actions: SessionActions = {
  message: true,
  answerQuestion: true,
  permission: { approve: true, reject: true },
  interrupt: true,
  openInTerminal: true,
  rewind: false,
}

const endedSession: Session = {
  ...session,
  updatedAt: '2026-01-01T05:32:00.000Z',
}

const endedSessionWithMerge = {
  ...endedSession,
  pullRequest: {
    number: 73,
    state: 'Open',
    owner: 'example-org',
    repo: 'example-service',
    title: 'Prepare the delivery retry change',
    headSha: 'fixture-merge-head',
    ciState: 'Successful',
    isCurrentBranch: true,
  },
} satisfies Session

const endedActions: SessionActions = {
  ...actions,
  message: false,
  answerQuestion: false,
  resume: true,
  interrupt: false,
}

const callbacks = {
  onAction: () => Promise.resolve(true),
  onSelectSession: () => undefined,
  onBack: () => undefined,
  onLater: () => undefined,
}

function StorySessionLinks({
  children,
  sessions,
  isMobile,
}: {
  children: ReactNode
  sessions: readonly Session[]
  isMobile: boolean
}) {
  const targets = useSessionLinkTargets(sessions)
  return (
    <MarkdownSessionLinksProvider sessions={targets} isMobile={isMobile}>
      {children}
    </MarkdownSessionLinksProvider>
  )
}

const meta = {
  component: ConversationPaneView,
  args: {
    session,
    messages: [] as ChatItem[],
    actions,
    actionsReady: true,
    loading: false,
    sending: false,
    error: null,
    ...callbacks,
  },
  decorators: [
    (Story, context) => (
      <div style={{ width: '100%', height: '900px', display: 'flex' }}>
        <StorySessionLinks
          sessions={context.args.sessions ?? []}
          isMobile={context.args.isMobile ?? false}
        >
          <Story />
        </StorySessionLinks>
      </div>
    ),
  ],
} satisfies Meta<typeof ConversationPaneView>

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

export const QuestionWaitsForAnAnswer: Story = {
  name: 'A question offers selectable choices',
  args: {
    messages: [
      {
        type: 'assistant',
        text: 'The retry flow is ready. Which policy should I use?',
      },
      {
        type: 'question',
        requestId: 'ask-request-retry-policy',
        questions: [
          {
            header: 'Cache policy',
            question: 'Which **cache window** should be used?',
            choices: [
              {
                label: 'Use a **brief window**',
                description: 'Refresh cached data soon.',
              },
              { label: 'Use an extended window' },
            ],
            multi_select: false,
            answer: null,
          },
        ],
      },
    ],
  },
}

export const ReplyWaitingCardsStayInConversation: Story = {
  name: 'Cards awaiting a reply stay in history above the listed waiting items',
  args: {
    messages: [
      {
        type: 'assistant',
        text: 'The configuration review is complete.',
      },
      {
        type: 'proposal',
        seq: 31,
        title: 'Use a staged rollout',
        summary: 'The selected plan is recorded in the original position.',
        options: [
          {
            label: 'Staged rollout',
            description: null,
            pros: [],
            cons: [],
            recommended: false,
          },
          {
            label: 'Immediate rollout',
            description: null,
            pros: [],
            cons: [],
            recommended: false,
          },
        ],
        answer: { choice: 0, comment: null },
        resolved: false,
        resolution: null,
        comment: null,
      },
      {
        type: 'question',
        requestId: 'request-retry-policy',
        questions: [
          {
            header: 'Retry policy',
            question: 'Which retry policy should be used?',
            choices: [{ label: 'Retry once' }, { label: 'Do not retry' }],
            multi_select: false,
            answer: 'Retry once',
          },
        ],
      },
      {
        type: 'assistant',
        text: 'I am preparing the final change.',
      },
      {
        type: 'proposal',
        seq: 32,
        title: 'Choose the alert destination',
        summary: 'Select where operational updates should appear.',
        options: [
          {
            label: 'Dashboard',
            description: null,
            pros: [],
            cons: [],
            recommended: true,
          },
          {
            label: 'Email',
            description: null,
            pros: [],
            cons: [],
            recommended: false,
          },
        ],
        answer: null,
        resolved: false,
        resolution: null,
        comment: null,
      },
      {
        type: 'question',
        requestId: 'request-notification-detail',
        questions: [
          {
            header: 'Notification detail',
            question: 'Should the alert include a short summary?',
            choices: [{ label: 'Yes' }, { label: 'No' }],
            multi_select: false,
            answer: null,
          },
        ],
      },
      {
        type: 'permission',
        requestId: 'permission-request-notification',
        tool: 'Write',
        description: 'Update the notification settings.',
      },
      {
        type: 'todo',
        seq: 33,
        title: 'Review the alert destination',
        detail: 'Confirm that the selected destination is available.',
        completed: false,
        resolution: null,
        comment: null,
      },
    ],
    pendingDescendantCards: [
      {
        sessionId: session.id,
        sessionTitle: session.title,
        own: true,
        item: {
          type: 'proposal',
          seq: 32,
          title: 'Choose the alert destination',
          summary: 'Select where operational updates should appear.',
          options: [
            {
              label: 'Dashboard',
              description: null,
              pros: [],
              cons: [],
              recommended: true,
            },
            {
              label: 'Email',
              description: null,
              pros: [],
              cons: [],
              recommended: false,
            },
          ],
          answer: null,
          resolved: false,
          resolution: null,
          createdAt: '2026-01-01T00:00:00Z',
          comment: null,
        },
      },
      {
        sessionId: session.id,
        sessionTitle: session.title,
        own: true,
        item: {
          type: 'todo',
          seq: 33,
          title: 'Review the alert destination',
          detail: 'Confirm that the selected destination is available.',
          folded: false,
          addedFolded: false,
          completed: false,
          resolution: null,
          createdAt: '2026-01-01T00:01:00Z',
          comment: null,
        },
      },
    ],
  },
}

export const ParentShowsChildProposal: Story = {
  name: 'The pending line counts a proposal from its child session.',
  args: {
    messages: [
      {
        type: 'assistant',
        text: 'The child session is waiting for a decision.',
      },
    ],
    pendingDescendantCards: [
      {
        sessionId: 'child-session',
        sessionTitle: 'Update retry strategy',
        item: {
          type: 'proposal',
          seq: 1,
          title: 'Choose a retry policy',
          summary: 'The child session has finished comparing these options.',
          options: [
            {
              label: 'Retry once',
              description: null,
              pros: [],
              cons: [],
              recommended: true,
            },
            {
              label: 'Do not retry',
              description: null,
              pros: [],
              cons: [],
              recommended: false,
            },
          ],
          answer: null,
          resolved: false,
          resolution: null,
          createdAt: '2026-01-01T00:00:00Z',
          comment: null,
        },
      },
    ],
  },
}

export const ParentShowsChildProposalOnPhone: Story = {
  name: 'The iPhone line includes a proposal from its child session.',
  decorators: [iPhoneViewportDecorator],
  args: { ...ParentShowsChildProposal.args, isMobile: true },
}

export const ParentShowsChildCritReview: Story = {
  name: 'A child waiting for review puts a line above the working status',
  args: {
    session: { ...session, category: 'in_progress', kind: null },
    sessions: [
      sessionWaitingForCritReview('child-session', {
        title: 'Update retry strategy',
        ancestorSessionIds: [session.id],
      }),
    ],
    messages: [
      {
        type: 'tool_in_progress',
        tool: 'Shell',
        target: 'cargo test --package example-client',
      },
    ],
  },
}

export const ParentShowsChildCritReviewOnPhone: Story = {
  name: 'The parent shows the child review line on an iPhone screen',
  decorators: [iPhoneViewportDecorator],
  args: { ...ParentShowsChildCritReview.args, isMobile: true },
}

export const ParentShowsChildTodo: Story = {
  name: 'The pending line counts a to-do from its child session.',
  args: {
    messages: [
      {
        type: 'assistant',
        text: 'A child session has a pending task.',
      },
    ],
    pendingDescendantCards: [
      {
        sessionId: 'child-session-design',
        sessionTitle: 'Prepare the service overview',
        item: {
          type: 'todo',
          seq: 2,
          title: 'Review the service overview',
          detail: 'Confirm that the overview covers the key workflows.',
          completed: false,
          resolution: null,
          createdAt: '2026-01-01T00:01:00Z',
          comment: null,
        },
      },
    ],
  },
}

export const ParentShowsChildTodoOnPhone: Story = {
  name: 'The iPhone line includes a to-do from its child session.',
  decorators: [iPhoneViewportDecorator],
  args: { ...ParentShowsChildTodo.args, isMobile: true },
}

export const ParentShowsCardsFromTwoChildren: Story = {
  name: 'Rows from two child sessions are listed above the composer',
  args: {
    messages: [],
    pendingDescendantCards: [
      {
        sessionId: 'child-session-policy',
        sessionTitle: 'Choose the retry policy',
        item: {
          type: 'proposal',
          seq: 3,
          title: 'Select a retry policy',
          summary: 'The child session compared the available approaches.',
          options: [
            {
              label: 'Retry once',
              description: null,
              pros: [],
              cons: [],
              recommended: true,
            },
            {
              label: 'Do not retry',
              description: null,
              pros: [],
              cons: [],
              recommended: false,
            },
          ],
          answer: null,
          resolved: false,
          resolution: null,
          createdAt: '2026-01-01T00:02:00Z',
          comment: null,
        },
      },
      {
        sessionId: 'child-session-docs',
        sessionTitle: 'Update the operations guide',
        item: {
          type: 'todo',
          seq: 4,
          title: 'Check the operations guide',
          detail: 'Verify the recovery steps.',
          completed: false,
          resolution: null,
          createdAt: '2026-01-01T00:03:00Z',
          comment: null,
        },
      },
    ],
  },
}

export const ParentShowsCardsFromTwoChildrenOnPhone: Story = {
  name: 'The iPhone lists rows from two child sessions above the composer',
  decorators: [iPhoneViewportDecorator],
  args: { ...ParentShowsCardsFromTwoChildren.args, isMobile: true },
}

export const ParentShowsOwnProposalWithChildCard: Story = {
  name: 'One pending line counts an own proposal and a child card.',
  args: {
    messages: [
      {
        type: 'proposal',
        seq: 5,
        title: 'Choose a rollout strategy',
        summary: 'Select the rollout approach for this session.',
        options: [
          {
            label: 'Stage the rollout',
            description: null,
            pros: [],
            cons: [],
            recommended: true,
          },
          {
            label: 'Roll out at once',
            description: null,
            pros: [],
            cons: [],
            recommended: false,
          },
        ],
        answer: null,
        resolved: false,
        resolution: null,
        comment: null,
      },
    ],
    pendingDescendantCards: [
      {
        sessionId: session.id,
        sessionTitle: session.title,
        own: true,
        item: {
          type: 'proposal',
          seq: 5,
          title: 'Choose a rollout strategy',
          summary: 'Select the rollout approach for this session.',
          options: [
            {
              label: 'Stage the rollout',
              description: null,
              pros: [],
              cons: [],
              recommended: true,
            },
            {
              label: 'Roll out at once',
              description: null,
              pros: [],
              cons: [],
              recommended: false,
            },
          ],
          answer: null,
          resolved: false,
          resolution: null,
          createdAt: '2026-01-01T00:02:00Z',
          comment: null,
        },
      },
      {
        sessionId: 'child-session-validation',
        sessionTitle: 'Validate the rollout',
        item: {
          type: 'proposal',
          seq: 6,
          title: 'Choose the validation window',
          summary: 'The child session is waiting for a validation window.',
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
          createdAt: '2026-01-01T00:03:00Z',
          comment: null,
        },
      },
    ],
  },
}

export const QueuedPromptAppearsAfterConversation: Story = {
  name: 'A queued prompt appears below the delivered conversation',
  args: {
    messages: [
      { type: 'user', text: 'Please summarize the current changes.' },
      {
        type: 'assistant',
        text: 'I am reviewing the current changes.',
      },
      {
        type: 'queued_user',
        content: [{ type: 'text', text: 'Also check the error handling.' }],
      },
    ],
  },
}

export const QuestionShowsSelectedAnswer: Story = {
  name: 'A question marks the choice selected by the user',
  args: {
    messages: [
      {
        type: 'question',
        questions: [
          {
            question: 'Which **cache window** should be used?',
            choices: [
              { label: 'Use a brief window' },
              { label: 'Use an extended window' },
            ],
            multi_select: false,
            answer: 'Use an extended window',
          },
        ],
      },
    ],
  },
}

export const QuestionShowsFreeformAnswer: Story = {
  name: 'A question shows an answer outside its listed choices',
  args: {
    messages: [
      {
        type: 'question',
        questions: [
          {
            question: 'Which **cache window** should be used?',
            choices: [
              { label: 'Use a brief window' },
              { label: 'Use an extended window' },
            ],
            multi_select: false,
            answer: 'Refresh the cache after each update',
          },
        ],
      },
    ],
  },
}

export const PausedSessionHasNoHeaderBadge: Story = {
  name: 'The desktop conversation header shows its title without a paused badge',
  args: {
    session: {
      ...session,
      category: 'done',
      kind: null,
      isPaused: true,
      unread: false,
    },
  },
}

export const PausedSessionHasNoHeaderBadgeOnIPhone: Story = {
  name: 'The iPhone conversation header shows its title without a paused badge',
  args: {
    isMobile: true,
    session: {
      ...session,
      category: 'done',
      kind: null,
      isPaused: true,
      unread: false,
    },
  },
  decorators: [iPhoneViewportDecorator],
}

export const StarredCanBeChangedFromTheIPhoneConversation: Story = {
  name: 'The iPhone conversation header shows the active Starred toggle',
  args: {
    isMobile: true,
    isToday: true,
  },
  decorators: [iPhoneViewportDecorator],
}

export const IPhoneConversationShowsTheSessionInfoSheet: Story = {
  name: 'The iPhone conversation shows the session info sheet',
  args: {
    isMobile: true,
    sessionInfoOpen: true,
    backgroundTasks: runningSubagents,
    sessionInfo: (
      <>
        <SessionInfoSheetSummary
          session={{ ...session, branch: 'feature/request-retry' }}
          usage={{
            sessionId: session.id,
            engine: 'claude',
            model: 'Sample 1.0',
            effort: 'medium',
            context: {
              usedTokens: 84_300,
              windowTokens: 200_000,
              usedPercentage: 42,
            },
            rateLimits: { fiveHour: null, sevenDay: null },
            version: '2.4.0',
            observedAt: '2026-01-01T05:32:00.000Z',
          }}
          onSelectSession={() => undefined}
        />
        {sessionInfo(true)}
      </>
    ),
  },
  decorators: [iPhoneViewportDecorator],
}

export const IPhoneConversationShowsAQuestion: Story = {
  name: 'The iPhone conversation shows messages and a question card',
  args: {
    isMobile: true,
    actions: { ...actions, interrupt: false },
    messages: [
      {
        type: 'user',
        from: 'Example project lead',
        text: 'Please add retry handling to the request client.',
      },
      {
        type: 'assistant',
        text: 'I added bounded retries. Which policy should I use?',
      },
      {
        type: 'tool_summary',
        summary: 'Edit client.ts · Read ×3 · Shell ×1',
      },
      {
        type: 'question',
        requestId: 'ask-request-mobile',
        questions: [
          {
            header: 'Cache policy',
            question: 'Should this cache use its default window?',
            choices: [
              { label: 'Yes, use the default window' },
              { label: 'No, choose another window' },
            ],
            multi_select: false,
            answer: null,
          },
        ],
      },
    ],
  },
  decorators: [iPhoneViewportDecorator],
}

export const IPhoneConversationShowsMultiplePendingCards: Story = {
  name: 'The iPhone keeps multiple pending replies in one line.',
  args: {
    isMobile: true,
    actions: { ...actions, interrupt: false },
    messages: [
      {
        type: 'assistant',
        text: 'Choose a rollout plan and confirm the alert details.',
      },
      {
        type: 'proposal',
        seq: 41,
        title: 'Choose how to roll out the retry policy',
        summary:
          'The selected plan determines how quickly the updated retry behavior reaches users.',
        options: [
          {
            label: 'Gradual rollout',
            description: 'Increase traffic in measured steps.',
            pros: ['Limits the impact of an unexpected regression.'],
            cons: ['Takes longer to reach all users.'],
            recommended: true,
          },
          {
            label: 'Immediate rollout',
            description: 'Enable the policy for everyone at once.',
            pros: ['Makes the improvement available sooner.'],
            cons: ['A regression would affect more users.'],
            recommended: false,
          },
          {
            label: 'Preview group',
            description: 'Enable the policy for a small group first.',
            pros: ['Provides early feedback from real traffic.'],
            cons: ['Requires a separate follow-up rollout.'],
            recommended: false,
          },
        ],
        answer: null,
        resolved: false,
        resolution: null,
        comment: null,
      },
      {
        type: 'todo',
        seq: 42,
        title: 'Confirm the rollout window',
        detail: 'Check that the staged rollout fits the release schedule.',
        completed: false,
        resolution: null,
        comment: null,
      },
      {
        type: 'question',
        requestId: 'request-mobile-alert-details',
        questions: [
          {
            header: 'Alert destination',
            question: 'Where should rollout alerts be sent?',
            choices: [{ label: 'Dashboard' }, { label: 'Email' }],
            multi_select: false,
            answer: null,
          },
          {
            header: 'Alert detail',
            question: 'What detail should each alert include?',
            choices: [
              { label: 'A short summary' },
              { label: 'The full change details' },
            ],
            multi_select: false,
            answer: null,
          },
          {
            header: 'Alert frequency',
            question: 'How often should progress updates be sent?',
            choices: [{ label: 'At each stage' }, { label: 'At completion' }],
            multi_select: false,
            answer: null,
          },
        ],
      },
    ],
  },
  decorators: [iPhoneViewportDecorator],
}

export const IPhoneConversationShowsItsWorkingStatus: Story = {
  name: 'The iPhone conversation keeps messages and working status above the composer',
  args: {
    isMobile: true,
    session: { ...session, category: 'in_progress', kind: null },
    messages: [
      {
        type: 'user',
        text: 'Please verify the retry limits before the next release.',
      },
      {
        type: 'assistant',
        text: 'The request client now caps attempts and preserves the original failure.',
      },
      {
        type: 'tool_summary',
        summary: 'Read ×2 · Edit client.ts · Shell ×1',
      },
      {
        type: 'assistant',
        text: 'I am checking the timeout path and the final error message.',
      },
      {
        type: 'tool_in_progress',
        tool: 'Shell',
        target: 'cargo test --package example-client',
      },
    ],
  },
  decorators: [iPhoneViewportDecorator],
}

export const PermissionWaitsForApproval: Story = {
  name: 'A permission request offers approval and rejection',
  args: {
    messages: [
      {
        type: 'assistant',
        text: 'I need to run the project formatter before continuing.',
      },
      {
        type: 'permission',
        requestId: 'permission-request-main',
        tool: 'Shell',
        description: 'Run the formatter on changed files.',
      },
    ],
  },
}

export const PermissionApprovalIsSending: Story = {
  name: 'The approval button shows that the request is being sent',
  args: {
    pendingPermissionActions: {
      'permission-request-main': {
        action: 'approve',
        status: 'sending',
        requestId: 'permission-request-main',
      },
    },
    messages: [
      {
        type: 'permission',
        requestId: 'permission-request-main',
        tool: 'Shell',
        description: 'Run the formatter on changed files.',
      },
    ],
  },
}

export const PermissionRejectionIsSending: Story = {
  name: 'The rejection button shows that the request is being sent',
  args: {
    pendingPermissionActions: {
      'permission-request-main': {
        action: 'reject',
        status: 'sending',
        requestId: 'permission-request-main',
      },
    },
    messages: [
      {
        type: 'permission',
        requestId: 'permission-request-main',
        tool: 'Shell',
        description: 'Run the formatter on changed files.',
      },
    ],
  },
}

export const PermissionApprovalWasSent: Story = {
  name: 'The permission card confirms that approval was sent',
  args: {
    pendingPermissionActions: {
      'permission-request-main': {
        action: 'approve',
        status: 'sent',
        requestId: 'permission-request-main',
      },
    },
    messages: [
      {
        type: 'permission',
        requestId: 'permission-request-main',
        tool: 'Shell',
        description: 'Run the formatter on changed files.',
      },
    ],
  },
}

export const IPhoneReviewHeaderOffersSessionInfo: Story = {
  name: 'The iPhone review header offers the session info from its title',
  args: {
    isMobile: true,
    sessionInfoOpen: false,
    session: {
      ...session,
      category: 'needs_action',
      kind: 'Review',
      webUis: [
        {
          name: 'Design editor',
          url: 'http://127.0.0.1:5000/design/sample/',
        },
      ],
    },
    messages: [
      {
        type: 'assistant',
        text: 'The implementation is ready for review.',
      },
    ],
  },
  decorators: [iPhoneViewportDecorator],
}

export const CodexOnlyOpensInTerminal: Story = {
  name: 'A Codex session sends questions and permissions to the terminal',
  args: {
    session: { ...session, engine: 'codex' },
    messages: [
      {
        type: 'question',
        questions: [
          {
            question: 'Which cache window should be used?',
            choices: [{ label: 'Window A' }, { label: 'Window B' }],
            multi_select: false,
            answer: null,
          },
        ],
      },
      {
        type: 'permission',
        requestId: 'permission-request-review',
        tool: 'Shell',
        description: 'Run the project formatter.',
      },
    ],
    actions: {
      message: true,
      answerQuestion: false,
      interrupt: true,
      openInTerminal: true,
      rewind: false,
    },
  },
}

export const AMessageIsSending: Story = {
  name: 'The composer shows that the message is sending',
  args: {
    sending: true,
  },
}

export const InterruptRequestIsSending: Story = {
  name: 'The interrupt control shows progress while its request is sending',
  args: {
    interruptPending: true,
  },
}

export const ImagesCanBeDropped: Story = {
  name: 'The conversation highlights image drops',
  args: {
    fileDropActive: true,
  },
}

export const TheConversationShowsOperationSummaries: Story = {
  name: 'The transcript shows messages and operation summaries',
  args: {
    messages: [
      {
        type: 'user',
        from: 'Service reliability',
        text: 'Add bounded retries to the request client.',
      },
      {
        type: 'assistant',
        text: 'I will keep retries limited and preserve the original error.',
      },
      {
        type: 'tool_summary',
        summary: '6 actions · 2 files edited · 12 tests passed',
      },
      {
        type: 'assistant',
        text: 'The retry limit now applies to transient failures only.',
      },
    ],
    actions: null,
  },
}

export const DesktopShowsSessionInfoDotsAndStarredControl: Story = {
  name: 'The desktop shows the session info dots beside the conversation and an inactive Starred control',
  args: {
    backgroundTasks: runningSubagents,
    isToday: false,
    sessionInfo: sessionInfo(false),
    sessionInfoDotGroups: [
      {
        name: 'Running',
        dots: [
          { key: 'sample-background-task', className: 'session-info-mark' },
        ],
      },
    ],
  },
}

export const DesktopShowsOpenSessionInfoAndStarredControl: Story = {
  name: 'The desktop shows the session info column and an active Starred control',
  args: {
    backgroundTasks: runningSubagents,
    isToday: true,
    sessionInfoOpen: true,
    sessionInfo: sessionInfo(false),
  },
}

export const DoneSessionCanBeClosed: Story = {
  name: 'A Done session exposes its Close action',
  args: {
    session: { ...session, category: 'done', kind: null },
    onClose: () => undefined,
  },
}

export const PeerMessagesAndEventsHaveTheirOwnDirection: Story = {
  name: 'The conversation separates peer messages from one-line events',
  args: {
    sessions: [
      session,
      {
        ...session,
        id: 'peer-session',
        title: 'Build verification',
        task: null,
        parent: null,
        ancestorSessionIds: [],
        pullRequest: null,
      },
    ],
    messages: [
      {
        type: 'user',
        text: 'Please verify the fictional build output.',
      },
      {
        type: 'peer',
        direction: 'to',
        session_id: 'peer-session',
        content: [
          { type: 'text', text: 'Please check the example validation step.' },
        ],
      },
      {
        type: 'peer',
        direction: 'from',
        session_id: 'peer-session',
        content: [{ type: 'text', text: 'The example step passed.' }],
      },
      {
        type: 'event',
        kind: 'armyknife',
        text: 'The delegated check has finished.',
        failed: false,
      },
      {
        type: 'event',
        kind: 'system',
        text: 'A fictional task was blocked.',
        failed: true,
      },
    ],
  },
}

export const AnActionFailureIsVisible: Story = {
  name: 'A failed action shows the server error',
  args: {
    messages: [
      {
        type: 'permission',
        requestId: 'permission-request-error',
        tool: 'Shell',
        description: 'Run the formatter on changed files.',
      },
    ],
    error: 'session pane is idle or unavailable',
  },
}

export const BackgroundTaskContinuesWhileTheSessionWaits: Story = {
  name: 'A background task remains visible while the session waits',
  args: {
    isMobile: true,
    backgroundTasks: [
      {
        id: 'fixture-task-one',
        description: 'Watch the build pipeline',
        elapsedSeconds: 128,
        kind: 'background_task',
      },
    ],
  },
}

export const OlderMessagesCanBeLoaded: Story = {
  name: 'The conversation offers older messages above the loaded page',
  args: {
    start: 40,
    messages: [
      { type: 'user', text: 'Check the example request flow.' },
      {
        type: 'assistant',
        text: 'The earlier part of the conversation is available on demand.',
      },
    ],
  },
}

export const OlderMessagesAreLoading: Story = {
  name: 'The conversation shows progress while older messages load',
  args: {
    start: 40,
    loadingOlder: true,
    messages: [
      { type: 'user', text: 'Check the example request flow.' },
      {
        type: 'assistant',
        text: 'The earlier part of the conversation is available on demand.',
      },
    ],
  },
}

export const CompactBoundarySeparatesConversation: Story = {
  name: 'A divider marks where the conversation was compacted',
  args: {
    messages: [
      {
        type: 'assistant',
        text: 'The earlier part of the conversation is summarized.',
      },
      {
        type: 'event',
        kind: 'compact_boundary',
        text: 'Context compacted',
        failed: false,
      },
      {
        type: 'assistant',
        text: 'The assistant continues after the conversation is compacted.',
      },
    ],
  },
}

export const EndedSessionCanBeResumed: Story = {
  name: 'An ended session offers a resume action',
  args: {
    session: endedSession,
    actions: endedActions,
  },
}

export const EndedSessionIsResuming: Story = {
  name: 'An ended session shows that it is resuming',
  args: {
    session: endedSession,
    actions: endedActions,
    isResuming: true,
  },
}

export const EndedMobileSessionCanBeResumed: Story = {
  name: 'The phone layout puts the resume action below the ended status',
  args: {
    session: endedSession,
    actions: endedActions,
    isMobile: true,
  },
  decorators: [iPhoneViewportDecorator],
}

export const EndedMobileSessionIsResuming: Story = {
  name: 'The phone layout disables resume while the session is resuming',
  args: {
    session: endedSession,
    actions: endedActions,
    isMobile: true,
    isResuming: true,
  },
  decorators: [iPhoneViewportDecorator],
}

export const EndedSessionCanStillMergeItsPullRequest: Story = {
  name: 'The merge band appears above the ended session notice',
  args: {
    session: endedSessionWithMerge,
    actions: endedActions,
  },
}

export const EndedIPhoneSessionCanStillMergeItsPullRequest: Story = {
  name: 'The iPhone merge band appears above the ended session notice',
  args: {
    isMobile: true,
    session: endedSessionWithMerge,
    actions: endedActions,
  },
  decorators: [iPhoneViewportDecorator],
}

export const NarrationAndAssistantAppearTogether: Story = {
  name: 'Narration and assistant text share the same conversation style',
  args: {
    messages: [
      {
        type: 'narration',
        text: 'Checking the fictional request before replying.',
      },
      {
        type: 'assistant',
        text: 'The example response is ready.',
      },
    ],
  },
}

const linkedMessageWindow: ChatItem[] = [
  { type: 'assistant', text: 'I checked the request details.' },
  {
    type: 'user',
    id: 'fixture-linked-message',
    text: 'Please keep this decision in view.',
  },
  { type: 'assistant', text: 'I will use the existing retry policy.' },
]

const latestMessageWindow: ChatItem[] = [
  { type: 'assistant', text: 'The change is ready for review.' },
  { type: 'user', text: 'Thank you.' },
]

const linkWindowArgs = {
  messages: latestMessageWindow,
  newerMessages: [],
  newerStart: linkedMessageWindow.length,
  latestStart: 100,
  linkedWindowMessages: linkedMessageWindow,
  linkedWindowStart: 0,
  linkedWindow: true,
  linkedMessage: {
    id: 'fixture-linked-message',
    onConsumed: () => undefined,
  },
  start: 0,
}

export const MessageLinkLandedWithGap: Story = {
  name: 'The linked message lands with a gap to the latest messages',
  args: linkWindowArgs,
}

export const MessageLinkGapIsLoading: Story = {
  name: 'The gap shows that newer messages are loading',
  args: {
    ...linkWindowArgs,
    gapLoading: true,
  },
}

export const MessageLinkReturnsToLatest: Story = {
  name: 'The latest conversation appears after returning from the link',
  args: {
    messages: latestMessageWindow,
    start: 0,
  },
}

export const LinkedMessageNoLongerExists: Story = {
  name: 'The latest conversation appears with a missing message notice',
  args: {
    messages: latestMessageWindow,
    linkedMessageMissing: true,
    start: 0,
  },
}

export const IPhoneLinkedMessageNoLongerExists: Story = {
  name: 'The iPhone shows a missing message notice above the latest conversation',
  args: {
    messages: latestMessageWindow,
    linkedMessageMissing: true,
    isMobile: true,
    start: 0,
  },
  decorators: [iPhoneViewportDecorator],
}

export const IPhoneMessageLinkLandedWithGap: Story = {
  name: 'The iPhone lands on the linked message with a gap below it',
  args: {
    ...linkWindowArgs,
    isMobile: true,
  },
  decorators: [iPhoneViewportDecorator],
}

export const IPhoneMessageLinkGapIsLoading: Story = {
  name: 'The iPhone gap shows that newer messages are loading',
  args: {
    ...linkWindowArgs,
    isMobile: true,
    gapLoading: true,
  },
  decorators: [iPhoneViewportDecorator],
}

export const IPhoneMessageLinkReturnsToLatest: Story = {
  name: 'The iPhone shows the latest conversation after returning',
  args: {
    messages: latestMessageWindow,
    isMobile: true,
    start: 0,
  },
  decorators: [iPhoneViewportDecorator],
}

// The height left above the phone keyboard.
const iPhoneAboveKeyboardDecorator: Decorator = (Story) => (
  <div
    className="story-mobile-layout"
    data-layout="mobile"
    style={{ width: 'min(390px, 100%)', height: '508px', display: 'flex' }}
  >
    <Story />
  </div>
)

const typingMessages: ChatItem[] = [
  { type: 'user', text: 'Please add retry handling to the request client.' },
  {
    type: 'assistant',
    text: 'I added bounded retries with a delay that doubles after each attempt. Requests that change data are not retried.',
  },
]

export const IPhoneReplyIsTyped: Story = {
  name: 'The iPhone keeps only the conversation and the reply while the reply is typed',
  args: {
    isMobile: true,
    messages: typingMessages,
    pendingDescendantCards: [sampleTodo(session, 1)],
    defaultTypingIn: 'reply',
  },
  decorators: [iPhoneAboveKeyboardDecorator],
}

export const IPhoneCardCommentIsTyped: Story = {
  name: 'The iPhone keeps only the conversation and the opened item while its comment is typed',
  args: {
    isMobile: true,
    messages: typingMessages,
    pendingDescendantCards: [sampleTodo(session, 1)],
    requestedCardKey: pendingCardKey(session.id, 'todo', 1),
    defaultTypingIn: 'card',
  },
  decorators: [iPhoneAboveKeyboardDecorator],
}

export const IPhoneQuestionAnswerIsTyped: Story = {
  name: 'The iPhone hides the reply while a free answer to a question is typed',
  args: {
    isMobile: true,
    messages: [
      ...typingMessages,
      {
        type: 'question',
        requestId: 'ask-request-typing',
        questions: [
          {
            question: 'Which retry policy should be used?',
            choices: [{ label: 'Three attempts' }, { label: 'Five attempts' }],
            multi_select: false,
            answer: null,
          },
        ],
      },
    ],
    defaultTypingIn: 'card',
  },
  decorators: [iPhoneAboveKeyboardDecorator],
}

export const PeerMessagesInARowOnIPhone: Story = {
  name: 'Peer messages in a row on an iPhone sit 8px apart before a user message',
  args: {
    isMobile: true,
    sessions: [{ ...session, id: 'peer-session', title: 'Build verification' }],
    messages: [
      {
        type: 'peer',
        direction: 'to',
        session_id: 'peer-session',
        content: [{ type: 'text', text: 'Please check the sample step.' }],
      },
      {
        type: 'peer',
        direction: 'from',
        session_id: 'peer-session',
        content: [{ type: 'text', text: 'The sample step passed.' }],
      },
      {
        type: 'peer',
        direction: 'to',
        failed: true,
        session_id: 'peer-session',
        content: [{ type: 'text', text: 'Please check the sample output.' }],
      },
      { type: 'user', text: 'Show the sample result.' },
    ],
  },
  decorators: [iPhoneViewportDecorator],
}

export const BarsHiddenWhileReadingOnPhone: Story = {
  name: 'The iPhone gives the whole screen to a conversation scrolled down',
  args: {
    isMobile: true,
    messages: [
      {
        type: 'user',
        id: 'sample-reading-request',
        text: 'Add retry handling to the request.',
      },
      ...Array.from({ length: 30 }, (_, index): ChatItem => ({
        type: 'assistant',
        id: `sample-reading-step-${String(index + 1)}`,
        text: `Step ${String(index + 1)}: checked how the request is retried.`,
      })),
    ],
    // Opens in the middle, below your message and above the latest.
    linkedMessage: {
      id: 'sample-reading-step-15',
      onConsumed: () => undefined,
    },
    defaultReading: true,
  },
  decorators: [iPhoneViewportDecorator],
}
