import type { Decorator, Meta, StoryObj } from '@storybook/react-vite'

import { PaneSnapshot } from '#components/pane-snapshot'

const decorator: Decorator = (Story) => (
  <div style={{ width: 640, padding: 16 }}>
    <Story />
  </div>
)

const phoneDecorator: Decorator = (Story) => (
  <div className="conversation-pane" data-mobile="true" style={{ width: 358 }}>
    <Story />
  </div>
)

const snapshot = {
  content: 'Agent CLI 1.2.3\nWaiting for input…',
  capturedAt: '2026-01-01T05:32:00.000Z',
  location: 'sample:2.1',
}

const meta = {
  component: PaneSnapshot,
  args: {
    repo: 'example/service',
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

export const LocationAndRepository: Story = {
  name: 'The header shows the tmux location and the repository',
  args: { snapshot, loading: false },
}

export const PhoneLocation: Story = {
  name: 'The phone header shows only the tmux location',
  args: { snapshot, loading: false, isMobile: true },
  decorators: [phoneDecorator],
}

export const LocationUnavailable: Story = {
  name: 'The header shows only the repository when the tmux location is unknown',
  args: {
    snapshot: {
      content: snapshot.content,
      capturedAt: snapshot.capturedAt,
    },
    loading: false,
  },
}

export const NoRepository: Story = {
  name: 'The header shows only the tmux location without a repository',
  args: { snapshot, loading: false, repo: '' },
}

export const LongLocation: Story = {
  name: 'A long tmux location is cut off before the time and Refresh',
  args: {
    snapshot: {
      ...snapshot,
      location: 'a-very-long-tmux-session-name-for-a-sample-workspace:12.3',
    },
    loading: false,
    repo: 'example-organization/a-service-with-a-long-repository-name',
  },
}
