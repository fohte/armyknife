import type { Meta, StoryObj } from '@storybook/react-vite'

import { RestartSessionConfirmation } from '#components/restart-session-confirmation'

const meta = {
  component: RestartSessionConfirmation,
  args: {
    sessionTitle: 'Update the deployment guide',
    onCancel: () => undefined,
    onConfirm: () => undefined,
  },
} satisfies Meta<typeof RestartSessionConfirmation>

export default meta
type Story = StoryObj<typeof meta>

export const Confirmation: Story = {
  name: 'The confirmation uses a primary action before current work stops',
}

export const MobileConfirmation: Story = {
  name: 'The mobile confirmation appears as a bottom sheet',
  args: { mobile: true },
}
