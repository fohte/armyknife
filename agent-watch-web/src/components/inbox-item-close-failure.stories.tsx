import type { Meta, StoryObj } from '@storybook/react-vite'

import { InboxItemCloseFailure } from '#components/inbox-item-close-failure'

const meta = {
  component: InboxItemCloseFailure,
  args: {
    reason: 'The session did not stop within 10 s.',
  },
  decorators: [
    (Story, context) => (
      <div style={{ width: context.args.isMobile === true ? 390 : 460 }}>
        <Story />
      </div>
    ),
  ],
} satisfies Meta<typeof InboxItemCloseFailure>

export default meta
type Story = StoryObj<typeof meta>

export const Retryable: Story = {
  name: 'A failed close gives its reason and a Retry button',
  args: { onRetry: () => undefined },
}

export const LongReason: Story = {
  name: 'A long reason is cut off before the Retry button',
  args: {
    reason:
      'Left in the worktree: 3 uncommitted files, branch not merged, 2 running processes',
    onRetry: () => undefined,
  },
}

export const NotRetryable: Story = {
  name: 'A close that cannot be retried has no button',
}

export const IPhone: Story = {
  name: 'The iPhone has a taller Retry button',
  args: { isMobile: true, onRetry: () => undefined },
}
