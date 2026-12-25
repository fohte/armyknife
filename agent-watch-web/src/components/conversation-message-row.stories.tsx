import type { Meta, StoryObj } from '@storybook/react-vite'

import { ConversationMessageRow } from '#components/conversation-message-row'
import type { ChatItem, SessionActions, UntilDoneResult } from '#types'

const actions: SessionActions = {
  message: true,
  answerQuestion: true,
  permission: { approve: true, reject: true },
  interrupt: true,
  openInTerminal: true,
  rewind: false,
}

const callbacks = {
  onAction: () => Promise.resolve(true),
  onOpenInTerminal: () => undefined,
  onSelectSession: () => undefined,
}

const meta = {
  component: ConversationMessageRow,
  args: {
    actions,
    actionsReady: true,
    isMobile: false,
    message: {
      type: 'assistant',
      text: 'The retry flow is ready for review.',
    } satisfies ChatItem,
    pendingAction: null,
    openInTerminalStatus: null,
    sessionEngine: 'claude',
    ...callbacks,
  },
} satisfies Meta<typeof ConversationMessageRow>

export default meta
type Story = StoryObj<typeof meta>

export const AssistantMessage: Story = {
  name: 'The assistant message shows formatted conversation text',
}

export const AssistantMessageActionsAreVisible: Story = {
  name: 'The assistant toolbar stays above a full-width first line',
  args: {
    sessionId: 'session-fixture',
    message: {
      type: 'assistant',
      id: 'message-fixture',
      text: 'A fictional assistant message continues across the conversation column so its first line reaches the far right edge without losing any characters.',
    },
    messageActionsOpen: true,
  },
}

export const PhoneAssistantMessageActionsAreVisible: Story = {
  name: 'The phone assistant message shows its copy menu after a tap',
  args: {
    isMobile: true,
    sessionId: 'session-fixture',
    message: {
      type: 'assistant',
      id: 'message-fixture',
      text: 'The example check is ready for review.',
    },
    messageActionsOpen: true,
    messageActionsIndex: 0,
  },
  render: (args) => (
    <div style={{ padding: '54px 10px 10px' }}>
      <ConversationMessageRow {...args} />
    </div>
  ),
}

export const NarrationInConversation: Story = {
  name: 'Narration follows the conversation in lighter text',
  args: {
    message: {
      type: 'narration',
      text: 'I will inspect the fictional request before answering.',
    },
  },
}

export const PermissionIncludesItsThoughtSummary: Story = {
  name: 'A permission request includes its grouped thought summary',
  args: {
    message: {
      type: 'permission',
      requestId: 'permission-request-fictional',
      tool: 'Read',
      description: 'Read the fictional source file.',
      items: [
        { type: 'thinking', text: 'Review the fictional source request.' },
        {
          type: 'tool_use',
          tool: 'Read',
          target: 'src/fixture.rs',
          failed: false,
        },
      ],
    },
  },
}

export const AnswerableQuestion: Story = {
  name: 'A pending question offers answer choices',
  args: {
    message: {
      type: 'question',
      requestId: 'ask-request-story',
      questions: [
        {
          header: 'Cache policy',
          question: 'Which cache window should be used?',
          choices: [{ label: 'Window A' }, { label: 'Window B' }],
          multi_select: false,
          answer: null,
        },
      ],
    },
  },
}

export const PermissionIsSending: Story = {
  name: 'A permission card shows an approval in progress',
  args: {
    message: {
      type: 'permission',
      requestId: 'permission-request-example',
      tool: 'Shell',
      description: 'Run the project formatter.',
    },
    pendingAction: {
      action: 'approve',
      status: 'sending',
      requestId: 'permission-request-example',
    },
  },
}

export const VibeModeTurnedOn: Story = {
  name: 'Turning on vibe mode appears as a centered event',
  args: {
    message: {
      type: 'event',
      kind: 'armyknife',
      text: 'Vibe mode turned on',
      failed: false,
      timestamp: new Date(2026, 10, 21, 10, 20).toISOString(),
    },
    now: new Date(2026, 10, 21, 10, 30),
  },
}

export const VibeModeTurnedOff: Story = {
  name: 'Turning off vibe mode appears as a centered event',
  args: {
    message: {
      type: 'event',
      kind: 'armyknife',
      text: 'Vibe mode turned off',
      failed: false,
      timestamp: new Date(2026, 10, 21, 10, 14).toISOString(),
    },
    now: new Date(2026, 10, 21, 10, 30),
  },
}

const pullRequestWaitResult = {
  taskId: 'fixture-wait-6817',
  targets: [
    {
      id: 'https://example.test/org/service/pull/6817',
      kind: 'github_pull_request',
      reference: 'https://example.test/org/service/pull/6817',
      title: 'Retry uploads after a rate limit',
      url: 'https://example.test/org/service/pull/6817',
      state: 'resolved',
    },
  ],
  occurredAt: '2030-05-02T10:00:00.000Z',
} satisfies Omit<UntilDoneResult, 'outcome'>

export const UntilDoneWaitResumed: Story = {
  name: 'The divider links the pull request that resumed the session',
  args: {
    now: new Date('2030-05-02T10:05:00.000Z'),
    message: {
      type: 'event',
      kind: 'armyknife',
      text: 'Retry uploads after a rate limit was merged · resumed',
      failed: false,
      timestamp: '2030-05-02T10:00:00.000Z',
      untilDoneResult: {
        outcome: 'resumed',
        ...pullRequestWaitResult,
      },
    },
  },
}

export const UntilDoneWaitChangesRequested: Story = {
  name: 'The neutral divider links the pull request that got changes requested',
  args: {
    now: new Date('2030-05-02T10:05:00.000Z'),
    message: {
      type: 'event',
      kind: 'armyknife',
      text: 'Retry uploads after a rate limit was not approved · changes requested · resumed',
      failed: false,
      timestamp: '2030-05-02T10:00:00.000Z',
      untilDoneResult: {
        outcome: 'resumed',
        ...pullRequestWaitResult,
        targets: pullRequestWaitResult.targets.map((target) => ({
          ...target,
          condition: 'changes_requested' as const,
        })),
      },
    },
  },
}

export const UntilDoneWaitNeedsAction: Story = {
  name: 'The divider links a pull request that returned the session to action',
  args: {
    now: new Date('2030-05-02T10:05:00.000Z'),
    message: {
      type: 'event',
      kind: 'armyknife',
      text: 'Retry uploads after a rate limit was closed without merging · back in Needs action',
      failed: true,
      timestamp: '2030-05-02T10:00:00.000Z',
      untilDoneResult: {
        outcome: 'failed',
        ...pullRequestWaitResult,
        targets: pullRequestWaitResult.targets.map((target) => ({
          ...target,
          state: 'failed' as const,
        })),
        reason: 'The pull request closed before merging.',
      },
    },
  },
}
