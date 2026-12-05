import type { Meta, StoryObj } from '@storybook/react-vite'

import { RestartSessionConfirmation } from '#components/restart-session-confirmation'
import type { Session } from '#types'

const workingSession: Pick<Session, 'category' | 'kind' | 'title'> = {
  category: 'in_progress',
  kind: null,
  title: 'Update the deployment guide',
}

const questionSession: Pick<Session, 'category' | 'kind' | 'title'> = {
  category: 'needs_action',
  kind: 'Question',
  title: 'Approve the deployment checklist',
}

const meta = {
  component: RestartSessionConfirmation,
  args: {
    session: workingSession,
    onCancel: () => undefined,
    onConfirm: () => undefined,
  },
} satisfies Meta<typeof RestartSessionConfirmation>

export default meta
type Story = StoryObj<typeof meta>

export const Confirmation: Story = {
  name: 'The confirmation uses a primary action before current work stops',
}

export const QuestionConfirmation: Story = {
  name: 'The confirmation shows a square status marker for a question',
  args: { session: questionSession },
}

export const MobileConfirmation: Story = {
  name: 'The mobile confirmation appears as a bottom sheet',
  args: { mobile: true },
}

export const MobileQuestionConfirmation: Story = {
  name: 'The mobile sheet shows a square status marker for a question',
  args: { mobile: true, session: questionSession },
}
