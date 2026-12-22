import type { Meta, StoryObj } from '@storybook/react-vite'

import { ConflictDiffActions } from '#components/review-document-conflict'

const meta = {
  component: ConflictDiffActions,
  args: {
    isMobile: false,
    onKeepMyVersion: () => undefined,
    onUseLatestAndReedit: () => undefined,
  },
} satisfies Meta<typeof ConflictDiffActions>

export default meta
type Story = StoryObj<typeof meta>

export const ComparisonChoicesStayAtThePanelBottom: Story = {
  name: 'The comparison offers both choices below the explanation.',
}

export const ComparisonChoicesFillTheIPhoneWidth: Story = {
  name: 'The iPhone comparison stacks full-width choices above the explanation.',
  args: { isMobile: true },
  parameters: { viewport: { defaultViewport: 'mobile2' } },
}
