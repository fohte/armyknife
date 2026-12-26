import type { Meta, StoryObj } from '@storybook/react-vite'

import { ActivityButton } from '#components/activity-button'

const meta = {
  component: ActivityButton,
  args: {
    drawer: true,
    activityCount: 2,
    onOpenActivity: () => undefined,
  },
} satisfies Meta<typeof ActivityButton>

export default meta
type Story = StoryObj<typeof meta>

export const PhoneDrawerShowsRunningActions: Story = {
  name: 'The phone drawer shows two running actions with a spinner.',
  args: { isRunning: true },
}

export const NavigationKeepsActivityVisibleWhenEmpty: Story = {
  name: 'The phone drawer keeps Activity muted before any actions run.',
  args: { activityCount: 0 },
}

export const PhoneDrawerShowsFinishedActivity: Story = {
  name: 'The phone drawer shows no count when only finished actions remain.',
}

export const PhoneDrawerShowsFailedActivity: Story = {
  name: 'The phone drawer shows two failed actions.',
  args: { failed: true },
}
