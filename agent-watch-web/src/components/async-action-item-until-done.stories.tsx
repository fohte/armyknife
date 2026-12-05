import '#components/async-action-feedback-host.css'
import '#components/async-action-item.css'

import type { Meta, StoryObj } from '@storybook/react-vite'
import { AlertCircle, Check } from 'lucide-react'

import type { AsyncAction } from '#async-action-feedback'
import { AsyncActionItemUntilDone } from '#components/async-action-item-until-done'

const resumed: AsyncAction & { kind: 'until_done' } = {
  id: 41,
  kind: 'until_done',
  sessionId: 'example-session-1',
  sessionTitle: 'Review the example rollout',
  untilDoneTarget: 'PR #42 was merged',
  status: 'untilDoneResumed',
  createdAt: 1_800_000_000_000,
}

const failed: AsyncAction & { kind: 'until_done' } = {
  id: 42,
  kind: 'until_done',
  sessionId: 'example-session-2',
  sessionTitle: 'Update the example guide',
  untilDoneTarget: 'PR #43',
  status: 'untilDoneFailed',
  error: 'The example request was closed without merging.',
  createdAt: 1_800_000_000_000,
}

const meta = {
  component: AsyncActionItemUntilDone,
  args: {
    action: resumed,
    form: 'toast',
    onOpenSession: () => undefined,
    onDetails: () => undefined,
  },
  decorators: [
    (Story, { args }) => {
      const state =
        args.action.status === 'untilDoneFailed' ? 'failure' : 'success'
      const Icon = state === 'failure' ? AlertCircle : Check
      const item = (
        <div
          className={`async-action-item async-action-item--${args.form} async-action-item--${state}`}
          style={{ width: '100%' }}
        >
          <Icon aria-hidden="true" size={args.form === 'row' ? 14 : 15} />
          <div className="async-action-item-content">
            <Story />
          </div>
        </div>
      )

      return (
        <div style={{ width: 'min(400px, calc(100vw - 32px))' }}>
          {args.form === 'toast' ? (
            <div
              className="async-action-toast-stack"
              style={{
                position: 'static',
                maxHeight: 'none',
                flexDirection: 'column',
                overflow: 'visible',
                pointerEvents: 'auto',
              }}
            >
              {item}
            </div>
          ) : (
            item
          )}
        </div>
      )
    },
  ],
} satisfies Meta<typeof AsyncActionItemUntilDone>

export default meta
type Story = StoryObj<typeof meta>

export const ResumedToast: Story = {
  name: 'The success toast names the target and session.',
}

export const ResumedToastOnIPhone: Story = {
  name: 'The iPhone success toast gives Open the full width.',
  parameters: { viewport: { defaultViewport: 'mobile2' } },
}

export const FailedToast: Story = {
  name: 'The failure toast shows its reason and both actions.',
  args: { action: failed },
}

export const FailedToastOnIPhone: Story = {
  name: 'The iPhone failure toast splits Open and Details evenly.',
  args: { action: failed },
  parameters: { viewport: { defaultViewport: 'mobile2' } },
}

export const ResumedActivity: Story = {
  name: 'Activity links the resumed session beside the target.',
  args: { action: resumed, form: 'row' },
}

export const ResumedActivityOnIPhone: Story = {
  name: 'iPhone Activity links the resumed session beside the target.',
  args: { action: resumed, form: 'row' },
  parameters: { viewport: { defaultViewport: 'mobile2' } },
}

export const FailedActivity: Story = {
  name: 'Activity links the failed session beside the target.',
  args: { action: failed, form: 'row' },
}

export const FailedActivityOnIPhone: Story = {
  name: 'iPhone Activity shows the target, session, and both actions.',
  args: { action: failed, form: 'row' },
  parameters: { viewport: { defaultViewport: 'mobile2' } },
}
