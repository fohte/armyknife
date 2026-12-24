import type { Meta, StoryObj } from '@storybook/react-vite'

import { PermissionCard } from '#components/permission-card'
import type { ChatItem, SessionActions } from '#types'

const permission: ChatItem = {
  type: 'permission',
  requestId: 'permission-request-example',
  tool: 'Bash',
  description: '',
  command: `printf '%s\\n' "Preparing preview with && kept inside quotes" && printf '%s\\n' ./sample/fixtures/generated/preview-output/long-path/example.json | sed 's/example/preview/' && printf '%s\\n' 'Preview completed'`,
}

const actions: SessionActions = {
  message: true,
  answerQuestion: false,
  permission: { approve: true, reject: true },
  interrupt: false,
  openInTerminal: true,
  rewind: false,
}

const callbacks = {
  onAction: () => undefined,
  onOpenInTerminal: () => undefined,
}

const meta = {
  component: PermissionCard,
  args: {
    message: permission,
    actions,
    actionsReady: true,
    pendingAction: null,
    isCodex: false,
    ...callbacks,
  },
} satisfies Meta<typeof PermissionCard>

export default meta
type Story = StoryObj<typeof meta>

export const WaitingForDecision: Story = {
  name: 'A permission request offers approval and rejection',
}

export const PermissionActionsOnIPhone: Story = {
  name: 'The iPhone permission card offers touch sized actions',
  decorators: [
    (Story) => (
      <div
        className="conversation-pane"
        data-mobile="true"
        style={{
          boxSizing: 'border-box',
          width: '100%',
          maxWidth: 390,
          padding: 16,
        }}
      >
        <Story />
      </div>
    ),
  ],
}

export const CodexApprovalIsAvailable: Story = {
  name: 'A Codex permission request offers web approval and rejection',
  args: {
    isCodex: true,
  },
}

export const FileReadShowsDescription: Story = {
  name: 'A file-read request shows its description',
  args: {
    message: {
      type: 'permission',
      requestId: 'permission-request-read-example',
      tool: 'Read',
      description: 'The assistant wants to inspect a sample file.',
    },
  },
}

export const LongTargetWithoutSpacesWraps: Story = {
  name: 'A long target without spaces wraps inside the card',
  args: {
    message: {
      type: 'permission',
      requestId: 'permission-request-long-target-example',
      tool: `mcp__sample__run({"value":"${'sample'.repeat(30)}"})`,
      description: `mcp__sample__run: {"value":"${'sample'.repeat(30)}"}`,
    },
  },
}

export const GroupedActivityShowsPendingToolWithoutStatus: Story = {
  name: 'Grouped pending activity does not show a success status',
  args: {
    message: {
      type: 'permission',
      requestId: 'permission-request-activity-example',
      tool: 'Read',
      description: 'The assistant wants to inspect a sample file.',
      items: [
        { type: 'thinking', text: 'Check the fictional file request.' },
        {
          type: 'tool_use',
          tool: 'Read',
          target: 'sample/source.ts',
          failed: false,
        },
      ],
    },
  },
}

export const ApprovalIsSending: Story = {
  name: 'The approval button shows that the request is being sent',
  args: {
    pendingAction: {
      action: 'approve',
      status: 'sending',
      requestId: 'permission-request-example',
    },
  },
}

export const RejectionIsSending: Story = {
  name: 'The rejection button shows that the request is being sent',
  args: {
    pendingAction: {
      action: 'reject',
      status: 'sending',
      requestId: 'permission-request-example',
    },
  },
}

export const ApprovalWasSent: Story = {
  name: 'The card confirms that approval was sent',
  args: {
    pendingAction: {
      action: 'approve',
      status: 'sent',
      requestId: 'permission-request-example',
    },
  },
}

export const RejectionWasSent: Story = {
  name: 'The card confirms that rejection was sent',
  args: {
    pendingAction: {
      action: 'reject',
      status: 'sent',
      requestId: 'permission-request-example',
    },
  },
}
