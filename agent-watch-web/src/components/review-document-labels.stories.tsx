import '#components/review-document-preview.css'

import type { Meta, StoryObj } from '@storybook/react-vite'
import type { ComponentType } from 'react'

import { ReviewDocumentLabels } from '#components/review-document-labels'

const desktopViewport = (Story: ComponentType) => (
  <div
    className="session-status-panel"
    data-size="desktop"
    style={{ width: '640px', padding: '16px' }}
  >
    <div style={{ width: '280px' }}>
      <Story />
    </div>
  </div>
)

const phoneViewport = (Story: ComponentType) => (
  <div
    className="session-status-panel"
    data-size="phone"
    style={{ width: '390px', padding: '16px' }}
  >
    <div style={{ width: '100%' }}>
      <Story />
    </div>
  </div>
)

const meta = {
  component: ReviewDocumentLabels,
  args: {
    disabled: false,
    initialInputValue: 'se',
    labels: ['enhancement', 'settings'],
    suggestions: ['security', 'server', 'settings', 'enhancement'],
    onChange: () => undefined,
  },
  decorators: [desktopViewport],
} satisfies Meta<typeof ReviewDocumentLabels>

export default meta
type Story = StoryObj<typeof meta>

export const DesktopSuggestionsOpen: Story = {
  name: 'The desktop Labels field shows matching suggestions',
}

export const PhoneSuggestionsOpen: Story = {
  name: 'The phone Labels field shows matching suggestions',
  decorators: [phoneViewport],
}
