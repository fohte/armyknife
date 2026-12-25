import type { Meta, StoryObj } from '@storybook/react-vite'

import { NewSessionKeyHints } from '#components/new-session-key-hints'

const meta = {
  component: NewSessionKeyHints,
  args: { mode: 'message' },
} satisfies Meta<typeof NewSessionKeyHints>

export default meta
type Story = StoryObj<typeof meta>

export const Message: Story = {
  name: 'The message field hints at starting and new lines',
}

export const List: Story = {
  name: 'An open list hints at moving and choosing',
  args: { mode: 'choose' },
}

export const Retry: Story = {
  name: 'The model failure hints at Tab to Retry',
  args: { mode: 'retry' },
}

export const Setting: Story = {
  name: 'A setting hints at Space to open it',
  args: { mode: 'open' },
}

export const Checkbox: Story = {
  name: 'The checkbox hints at Space to toggle it',
  args: { mode: 'toggle' },
}

export const StartButton: Story = {
  name: 'The send button hints at Enter to start',
  args: { mode: 'start' },
}

export const Button: Story = {
  name: 'Other buttons hint at moving on',
  args: { mode: 'next' },
}

export const Locked: Story = {
  name: 'A starting session hints only at closing',
  args: { mode: 'locked' },
}
