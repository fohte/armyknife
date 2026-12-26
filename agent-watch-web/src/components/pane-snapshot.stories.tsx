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

const longSnapshot = {
  ...snapshot,
  location:
    'example-organization/a-service-with-a-very-long-repository-name:12.3',
}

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

export const Location: Story = {
  name: 'The header shows the tmux location',
  args: { snapshot, loading: false },
}

export const PhoneLocation: Story = {
  name: 'The phone header shows the tmux location',
  args: { snapshot, loading: false, isMobile: true },
  decorators: [phoneDecorator],
}

export const LocationUnavailable: Story = {
  name: 'The header shows nothing beside Pane when the tmux location is unknown',
  args: {
    snapshot: {
      content: snapshot.content,
      capturedAt: snapshot.capturedAt,
    },
    loading: false,
  },
}

export const LongLocation: Story = {
  name: 'A long session name is cut off while the window and pane numbers stay',
  args: { snapshot: longSnapshot, loading: false },
}

export const PhoneLongLocation: Story = {
  name: 'The phone header keeps the window and pane numbers after a long session name',
  args: { snapshot: longSnapshot, loading: false, isMobile: true },
  decorators: [phoneDecorator],
}
