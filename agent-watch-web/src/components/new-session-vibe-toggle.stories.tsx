import type { Meta, StoryObj } from '@storybook/react-vite'

import { NewSessionVibeToggle } from '#components/new-session-vibe-toggle'

const meta = {
  component: NewSessionVibeToggle,
  args: {
    on: false,
    access: 'allowed',
    note: null,
    directoryName: 'example/notification-service',
    place: 'pane',
    onPress: () => undefined,
    onDismissNote: () => undefined,
    onRetry: () => undefined,
  },
  decorators: [
    (Story) => (
      <div
        style={{
          display: 'flex',
          justifyContent: 'flex-end',
          width: 420,
          paddingBottom: 160,
        }}
      >
        <Story />
      </div>
    ),
  ],
} satisfies Meta<typeof NewSessionVibeToggle>

export default meta
type Story = StoryObj<typeof meta>

export const Off: Story = {
  name: 'Vibe mode is off and can be turned on',
}

export const On: Story = {
  name: 'Vibe mode is on with a filled bolt',
  args: { on: true },
}

export const TurnedOn: Story = {
  name: 'The note says what vibe mode allows right after it is turned on',
  args: { on: true, note: 'on' },
}

export const Checking: Story = {
  name: 'The button is grey while the repository is checked',
  args: { access: 'checking' },
}

export const Denied: Story = {
  name: 'The note says why a repository does not allow vibe mode',
  args: {
    access: 'denied',
    note: 'denied',
    directoryName: 'example/dashboard',
  },
}

export const TurnedOff: Story = {
  name: 'The note says vibe mode was turned off for the repository',
  args: {
    access: 'denied',
    note: 'turned-off',
    directoryName: 'example/dashboard',
  },
}

export const CheckFailed: Story = {
  name: 'A failed check has a red border and offers Retry',
  args: { access: 'failed', note: 'failed' },
}

export const OnIPhone: Story = {
  name: 'On iPhone the button and Retry are taller',
  args: { access: 'failed', note: 'failed', isMobile: true },
}

export const Disabled: Story = {
  name: 'The button is dimmed while a session starts',
  args: { on: true, disabled: true },
}
