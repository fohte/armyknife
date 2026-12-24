import type { Meta, StoryObj } from '@storybook/react-vite'

import { CommandCode } from '#components/command-code'

const meta = {
  component: CommandCode,
  args: {
    code: 'git status --short',
    state: { status: 'idle' },
  },
  decorators: [
    (Story, { parameters }) => (
      <p
        style={{
          maxWidth: parameters['phone'] === true ? 358 : 652,
          color: 'var(--aw-text-body)',
          fontSize: parameters['phone'] === true ? 15 : 14,
          lineHeight: 1.7,
        }}
      >
        The changes can be checked with <Story /> before the branch is pushed.
      </p>
    ),
  ],
} satisfies Meta<typeof CommandCode>

export default meta
type Story = StoryObj<typeof meta>

const phone = {
  parameters: { phone: true, viewport: { defaultViewport: 'mobile1' } },
}

export const Idle: Story = {
  name: 'A command in a sentence ends with a triangle before it has run',
}

export const IPhoneIdle: Story = {
  ...phone,
  name: 'A command in a sentence on an iPhone ends with a triangle before it has run',
}

export const Running: Story = {
  name: 'The icon of a running command spins',
  args: { state: { status: 'running', elapsedSeconds: 2 } },
}

export const IPhoneRunning: Story = {
  ...Running,
  ...phone,
  name: 'The icon of a running command spins on an iPhone',
}

export const Succeeded: Story = {
  name: 'A command that ran ends with a check',
  args: { state: { status: 'succeeded' } },
}

export const IPhoneSucceeded: Story = {
  ...Succeeded,
  ...phone,
  name: 'A command that ran on an iPhone ends with a check',
}

export const Failed: Story = {
  name: 'A command that failed ends with a cross',
  args: { state: { status: 'failed', exitCode: 1 } },
}

export const IPhoneFailed: Story = {
  ...Failed,
  ...phone,
  name: 'A command that failed on an iPhone ends with a cross',
}

export const TimedOut: Story = {
  name: 'A command that timed out ends with a cross',
  args: { state: { status: 'timedOut' } },
}

export const IPhoneTimedOut: Story = {
  ...TimedOut,
  ...phone,
  name: 'A command that timed out on an iPhone ends with a cross',
}

export const Cancelled: Story = {
  name: 'A cancelled command ends with a struck circle',
  args: { state: { status: 'cancelled' } },
}

export const IPhoneCancelled: Story = {
  ...Cancelled,
  ...phone,
  name: 'A cancelled command on an iPhone ends with a struck circle',
}

export const Long: Story = {
  name: 'A command longer than a line wraps inside its button',
  args: {
    code: './scripts/smoke.sh --env staging --output /sample/output/result.json --format machine-readable --retries 3',
  },
}
