import type { Meta, StoryObj } from '@storybook/react-vite'

import { AsyncActionDraftControls } from '#components/async-action-draft-controls'

const meta = {
  component: AsyncActionDraftControls,
} satisfies Meta<typeof AsyncActionDraftControls>

export default meta
type Story = StoryObj<typeof meta>

export const Conflict: Story = {
  name: 'a toast about a rewritten draft offers Compare',
  args: { status: 'draftConflict', form: 'toast' },
}

export const EditorUnresponsive: Story = {
  name: 'a refusal by an unresponsive editor offers Open draft',
  args: { status: 'editorUnresponsive', form: 'toast' },
}
