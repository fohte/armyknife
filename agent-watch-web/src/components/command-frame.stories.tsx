import type { Meta, StoryObj } from '@storybook/react-vite'

import type { CodeBlockRunState } from '#components/code-block-toolbar'
import { CommandFrame } from '#components/command-frame'
import { sampleCommandOutput } from '#components/command-output-fixtures.test'
import { MobileSheet } from '#components/mobile-sheet'
import { SettledCardContext } from '#components/settled-card-context'

const run = (state: CodeBlockRunState) => ({
  state,
  onRun: () => undefined,
  onCancel: () => undefined,
  onStop: () => undefined,
})

const meta = {
  component: CommandFrame,
  args: {
    cwd: '~/src/example/service',
    run: run({ status: 'idle' }),
    copyStatus: 'idle',
    onCopy: () => undefined,
  },
} satisfies Meta<typeof CommandFrame>

export default meta
type Story = StoryObj<typeof meta>

const phone: Pick<Story, 'decorators' | 'parameters'> = {
  parameters: { viewport: { defaultViewport: 'mobile1' } },
  decorators: [
    (Story) => (
      <div
        className="story-mobile-layout"
        data-layout="mobile"
        style={{ width: 'min(390px, 100%)', height: 844, position: 'relative' }}
      >
        <MobileSheet label="Command" onClose={() => undefined}>
          <Story />
        </MobileSheet>
      </div>
    ),
  ],
}

export const Idle: Story = {
  name: 'The frame names the directory and offers Run and Copy',
}

export const IPhoneIdle: Story = {
  ...phone,
  name: 'The sheet names the directory and offers Run and Copy',
}

const onSettledCard: NonNullable<Story['decorators']> = [
  (Story) => (
    <SettledCardContext.Provider value={{ choice: null, answers: null }}>
      <Story />
    </SettledCardContext.Provider>
  ),
]

export const Settled: Story = {
  name: 'The frame of a settled card shows Run faded and disabled',
  decorators: onSettledCard,
}

export const IPhoneSettled: Story = {
  ...phone,
  name: 'The sheet of a settled card shows Run faded and disabled',
  decorators: [onSettledCard, phone.decorators ?? []].flat(),
}

export const Counting: Story = {
  name: 'The frame counts down and offers only Cancel',
  args: {
    run: run({ status: 'counting', seconds: 3, cwd: '~/src/example/service' }),
  },
}

export const IPhoneCounting: Story = {
  ...Counting,
  ...phone,
  name: 'The sheet counts down and offers only Cancel',
}

export const Running: Story = {
  name: 'The frame shows the elapsed time and Cancel while the command runs',
  args: { run: run({ status: 'running', elapsedSeconds: 2 }) },
}

export const IPhoneRunning: Story = {
  ...Running,
  ...phone,
  name: 'The sheet shows the elapsed time and Cancel while the command runs',
}

export const RunningOverAnHour: Story = {
  name: 'The frame shows hours once the command has run for over an hour',
  args: { run: run({ status: 'running', elapsedSeconds: 3734 }) },
}

export const IPhoneRunningOverAnHour: Story = {
  ...RunningOverAnHour,
  ...phone,
  parameters: { viewport: { defaultViewport: 'mobile2' } },
  name: 'The sheet shows hours once the command has run for over an hour',
}

export const Cancelling: Story = {
  name: 'The frame shows that the command is being cancelled',
  args: { run: run({ status: 'cancelling' }) },
}

export const IPhoneCancelling: Story = {
  ...Cancelling,
  ...phone,
  name: 'The sheet shows that the command is being cancelled',
}

export const RunningWithOutput: Story = {
  name: 'The frame shows the output under the running command',
  args: {
    run: run({
      status: 'running',
      elapsedSeconds: 84,
      output: sampleCommandOutput,
    }),
  },
}

export const IPhoneRunningWithOutput: Story = {
  ...RunningWithOutput,
  ...phone,
  name: 'The sheet shows the output under the running command',
}

export const CancellingWithOutput: Story = {
  name: 'The output stays while the command is being cancelled',
  args: {
    run: run({ status: 'cancelling', output: sampleCommandOutput }),
  },
}

export const IPhoneCancellingWithOutput: Story = {
  ...CancellingWithOutput,
  ...phone,
  name: 'The output stays in the sheet while the command is being cancelled',
}

export const Cancelled: Story = {
  name: 'The frame of a cancelled command offers its output and another run',
  args: { run: run({ status: 'cancelled', onShowOutput: () => undefined }) },
}

export const IPhoneCancelled: Story = {
  ...Cancelled,
  ...phone,
  name: 'The sheet of a cancelled command offers its output and another run',
}

export const Succeeded: Story = {
  name: 'The frame of a command that ran offers its output and another run',
  args: {
    run: run({ status: 'succeeded', onShowOutput: () => undefined }),
  },
}

export const IPhoneSucceeded: Story = {
  ...Succeeded,
  ...phone,
  name: 'The sheet of a command that ran offers its output and another run',
}

export const Failed: Story = {
  name: 'The frame shows the exit code of a failed run',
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
  name: 'The sheet shows the exit code of a failed run',
}
