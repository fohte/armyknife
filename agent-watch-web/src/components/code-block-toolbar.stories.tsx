import '#components/syntax-code-block.css'

import type { Meta, StoryObj } from '@storybook/react-vite'

import {
  type CodeBlockRunState,
  CodeBlockToolbar,
} from '#components/code-block-toolbar'

const run = (state: CodeBlockRunState) => ({
  state,
  onRun: () => undefined,
  onCancel: () => undefined,
  onStop: () => undefined,
})

const phone = {
  parameters: { viewport: { defaultViewport: 'mobile1' } },
}

const meta = {
  component: CodeBlockToolbar,
  args: {
    language: 'sh',
    copyStatus: 'idle',
    onCopy: () => undefined,
  },
  decorators: [
    (Story) => (
      <div className="syntax-code-block-container">
        <Story />
      </div>
    ),
  ],
} satisfies Meta<typeof CodeBlockToolbar>

export default meta
type Story = StoryObj<typeof meta>

export const Idle: Story = {
  name: 'The toolbar offers to run the block before it has run',
  args: { run: run({ status: 'idle' }) },
}

export const IPhoneIdle: Story = {
  ...Idle,
  ...phone,
  name: 'The iPhone toolbar offers to run the block before it has run',
}

export const Counting: Story = {
  name: 'The toolbar counts down in the working directory and offers Cancel',
  args: {
    run: run({ status: 'counting', seconds: 3, cwd: '~/src/example' }),
  },
}

export const IPhoneCounting: Story = {
  ...Counting,
  ...phone,
  name: 'The iPhone toolbar counts down in the working directory and offers Cancel',
}

export const Running: Story = {
  name: 'The toolbar shows the elapsed time and Cancel while the command runs',
  args: {
    run: run({ status: 'running', elapsedSeconds: 84 }),
  },
}

export const IPhoneRunning: Story = {
  ...Running,
  ...phone,
  name: 'The iPhone toolbar shows the elapsed time and Cancel while the command runs',
}

export const RunningOverAnHour: Story = {
  name: 'The toolbar shows hours once the command has run for over an hour',
  args: {
    run: run({ status: 'running', elapsedSeconds: 3734 }),
  },
}

export const IPhoneRunningOverAnHour: Story = {
  ...RunningOverAnHour,
  parameters: { viewport: { defaultViewport: 'mobile2' } },
  name: 'The iPhone toolbar shows hours once the command has run for over an hour',
}

export const Cancelling: Story = {
  name: 'The toolbar shows that the command is being cancelled',
  args: { run: run({ status: 'cancelling' }) },
}

export const IPhoneCancelling: Story = {
  ...Cancelling,
  ...phone,
  name: 'The iPhone toolbar shows that the command is being cancelled',
}

export const Cancelled: Story = {
  name: 'The toolbar links a cancelled run to its output',
  args: {
    run: run({ status: 'cancelled', onShowOutput: () => undefined }),
  },
}

export const IPhoneCancelled: Story = {
  ...Cancelled,
  ...phone,
  name: 'The iPhone toolbar links a cancelled run to its output',
}

export const Succeeded: Story = {
  name: 'The toolbar links a successful run to its output',
  args: {
    run: run({ status: 'succeeded', onShowOutput: () => undefined }),
  },
}

export const IPhoneSucceeded: Story = {
  ...Succeeded,
  ...phone,
  name: 'The iPhone toolbar links a successful run to its output',
}

export const Failed: Story = {
  name: 'The toolbar shows the exit code of a failed run',
  args: {
    run: run({
      status: 'failed',
      exitCode: 1,
      onShowOutput: () => undefined,
    }),
  },
}

export const IPhoneFailed: Story = {
  ...Failed,
  ...phone,
  name: 'The iPhone toolbar shows the exit code of a failed run',
}
