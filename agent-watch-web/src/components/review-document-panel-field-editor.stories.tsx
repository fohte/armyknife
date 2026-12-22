import '#components/review-document-panel.css'

import type { Meta, StoryObj } from '@storybook/react-vite'
import type { ComponentType } from 'react'

import { ReviewDocumentPanelFieldEditor } from '#components/review-document-panel-field-editor'

const viewport = (Story: ComponentType) => (
  <section
    className="review-document-frontmatter"
    style={{ width: '520px', background: '#0f0f0f' }}
  >
    <h2>FRONTMATTER</h2>
    <dl className="review-document-fields">
      <Story />
    </dl>
  </section>
)

const meta = {
  component: ReviewDocumentPanelFieldEditor,
  args: {
    name: 'Retry delay',
    path: ['retryDelay'],
    value: 'A brief pause between attempts',
    disabled: false,
    onChange: () => undefined,
  },
  decorators: [viewport],
} satisfies Meta<typeof ReviewDocumentPanelFieldEditor>

export default meta
type Story = StoryObj<typeof meta>

export const StringField: Story = {
  name: 'A string field shows its current value',
}

export const NumberField: Story = {
  name: 'A number field shows its current value',
  args: { name: 'Retry count', path: ['retryCount'], value: 3 },
}

export const BooleanField: Story = {
  name: 'A boolean field shows its current value',
  args: { name: 'Enabled', path: ['enabled'], value: true },
}

export const ArrayField: Story = {
  name: 'An array field shows each item in order',
  args: {
    name: 'Channels',
    path: ['channels'],
    value: ['email', 'push'],
  },
}

export const NestedObject: Story = {
  name: 'A nested object shows each child field',
  args: {
    name: 'Delivery settings',
    path: ['delivery'],
    value: { retryCount: 3, enabled: true },
  },
}

export const DisabledField: Story = {
  name: 'A field is disabled while the draft is saving',
  args: { disabled: true },
}
