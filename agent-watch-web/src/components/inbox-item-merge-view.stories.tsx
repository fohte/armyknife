import type { Meta, StoryObj } from '@storybook/react-vite'

import { InboxItemMergeView } from '#components/inbox-item-merge-view'

const meta = {
  component: InboxItemMergeView,
  args: {
    pullRequest: {
      number: 12,
      state: 'Open',
      owner: 'example',
      repo: 'service',
      title: 'Limit the retries',
      headSha: 'sample-head',
      ciState: 'Successful',
    },
    isMobile: false,
    onMerge: () => undefined,
    onRetry: () => undefined,
  },
  // Inside the app shell, whose button styles the sizes have to beat.
  decorators: [
    (Story, { args }) => (
      <div className="agent-watch-shell">
        <div
          className="inbox-item-pane"
          data-mobile={args.isMobile ? 'true' : undefined}
          style={{ width: args.isMobile ? 390 : 700 }}
        >
          <Story />
        </div>
      </div>
    ),
  ],
} satisfies Meta<typeof InboxItemMergeView>

export default meta
type Story = StoryObj<typeof meta>

export const Ready: Story = {
  name: 'The merge button stands below the check result',
}

export const Merging: Story = {
  name: 'While merging, the button is disabled and spins',
  args: { mergeStatus: 'merging' },
}

export const Queued: Story = {
  name: 'A merge in the merge queue says it is queued',
  args: { mergeStatus: 'queued' },
}

export const Failed: Story = {
  name: 'A failed merge offers to retry',
  args: { mergeStatus: 'mergeFailed', error: 'Sample failure' },
}

export const Merged: Story = {
  name: 'A merged pull request says so until the item leaves',
  args: { mergeStatus: 'merged' },
}

export const Conflicting: Story = {
  name: 'A pull request that started to conflict says why it cannot merge',
  args: {
    pullRequest: {
      number: 12,
      state: 'Open',
      headSha: 'sample-head',
      ciState: 'Successful',
      mergeable: 'CONFLICTING',
    },
  },
}

export const PhoneReady: Story = {
  name: 'On a phone, the merge button is tall',
  args: { isMobile: true },
}

export const PhoneMerging: Story = {
  name: 'On a phone, a running merge keeps the tall button',
  args: { isMobile: true, mergeStatus: 'merging' },
}

export const PhoneQueued: Story = {
  name: 'On a phone, a queued merge keeps the tall button',
  args: { isMobile: true, mergeStatus: 'queued' },
}

export const PhoneFailed: Story = {
  name: 'On a phone, a failed merge has a tall retry button',
  args: { isMobile: true, mergeStatus: 'mergeFailed', error: 'Sample failure' },
}
