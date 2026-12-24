import type { Meta, StoryObj } from '@storybook/react-vite'

import { InboxItemAge } from '#components/inbox-item-age'

const meta = {
  component: InboxItemAge,
  args: { since: Date.now() - 240_000 },
} satisfies Meta<typeof InboxItemAge>

export default meta
type Story = StoryObj<typeof meta>

export const Minutes: Story = {
  name: 'The age counts the minutes since the item started waiting',
}
