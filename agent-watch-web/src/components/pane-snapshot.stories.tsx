import type { Decorator, Meta, StoryObj } from '@storybook/react-vite'

import { PaneSnapshot } from '#components/pane-snapshot'

const decorator: Decorator = (Story) => (
  <div style={{ width: 640, padding: 16 }}>
    <Story />
  </div>
)

const meta = {
  component: PaneSnapshot,
  args: {
    snapshot: null,
    loading: true,
    error: null,
    isMobile: false,
    onRefresh: () => undefined,
  },
  decorators: [decorator],
} satisfies Meta<typeof PaneSnapshot>

export default meta
type Story = StoryObj<typeof meta>

export const Loading: Story = {
  name: 'The pane shows a loading message before its first capture',
}

export const LoadFailed: Story = {
  name: 'The pane explains when its capture request fails',
  args: { loading: false, error: 'The session pane is unavailable.' },
}
