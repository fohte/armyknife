import type { Meta, StoryObj } from '@storybook/react-vite'
import type { ComponentType } from 'react'

import { ReviewDocumentTitleField } from '#components/review-document-title-field'

const viewport = (Story: ComponentType) => (
  <div
    className="session-status-panel"
    data-size="desktop"
    style={{ width: '520px', padding: '12px 24px', background: '#0a0a0a' }}
  >
    <Story />
  </div>
)

const meta = {
  component: ReviewDocumentTitleField,
  args: {
    label: 'PR title',
    ariaLabel: 'Draft title',
    value: 'Adjust the retry delay',
    disabled: false,
    onChange: () => undefined,
  },
  decorators: [viewport],
} satisfies Meta<typeof ReviewDocumentTitleField>

export default meta
type Story = StoryObj<typeof meta>

export const EditablePrTitle: Story = {
  name: 'The PR title is editable in the frontmatter section',
}

export const DisabledPrTitle: Story = {
  name: 'The PR title is disabled while the draft is being saved',
  args: { disabled: true },
}
