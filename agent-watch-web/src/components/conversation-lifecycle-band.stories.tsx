import type { Decorator, Meta, StoryObj } from '@storybook/react-vite'

import { ConversationLifecycleBand } from '#components/conversation-lifecycle-band'

const decorator: Decorator = (Story) => (
  <div className="conversation-pane" style={{ width: 800 }}>
    <Story />
  </div>
)

const meta = {
  component: ConversationLifecycleBand,
  args: {
    endedAt: '2026-01-01T05:32:00.000Z',
    startup: 'pending',
    startupAt: '2026-01-01T05:32:00.000Z',
    startKind: 'resumed',
    isEnded: true,
    isResuming: true,
    canResume: true,
    isMobile: false,
    canOpenInTerminal: true,
    paneVisible: false,
    pane: null,
    onResume: () => undefined,
    onTogglePane: () => undefined,
    onOpenInTerminal: () => undefined,
    onRetry: () => undefined,
    onClose: () => undefined,
  },
  decorators: [decorator],
} satisfies Meta<typeof ConversationLifecycleBand>

export default meta
type Story = StoryObj<typeof meta>

export const SessionIsResuming: Story = {
  name: 'The lifecycle band keeps the existing resuming state',
}
