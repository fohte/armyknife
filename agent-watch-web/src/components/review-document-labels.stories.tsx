import '#components/review-document-preview.css'

import type { Meta, StoryObj } from '@storybook/react-vite'
import type { ComponentType } from 'react'

import { ReviewDocumentLabels } from '#components/review-document-labels'

function issueMetadata(Story: ComponentType) {
  return (
    <div className="review-document-panel" data-view="edit">
      <section className="review-document-frontmatter review-document-issue-frontmatter">
        <h2>FRONTMATTER</h2>
        <dl className="review-document-issue-fields">
          <dt>Labels</dt>
          <dd className="review-document-issue-labels">
            <Story />
          </dd>
          <dt>Assignees</dt>
          <dd className="review-document-issue-assignees">
            <button className="review-document-issue-add-button" type="button">
              + Add assignee
            </button>
          </dd>
        </dl>
      </section>
    </div>
  )
}

const desktopViewport = (Story: ComponentType) => (
  <div
    className="session-status-panel"
    data-size="desktop"
    style={{ width: '640px', height: '620px', display: 'flex' }}
  >
    <div style={{ width: '100%', overflow: 'auto', padding: '12px' }}>
      {issueMetadata(Story)}
    </div>
  </div>
)

const phoneViewport = (Story: ComponentType) => (
  <div
    className="session-status-panel"
    data-size="phone"
    style={{ width: '390px', height: '844px', display: 'flex' }}
  >
    <div style={{ width: '100%', overflow: 'auto', padding: '12px' }}>
      {issueMetadata(Story)}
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
} satisfies Meta<typeof ReviewDocumentLabels>

export default meta
type Story = StoryObj<typeof meta>

export const DesktopSuggestionsOpen: Story = {
  name: 'The desktop Labels field shows matching suggestions',
  decorators: [desktopViewport],
}

export const PhoneSuggestionsOpen: Story = {
  name: 'The phone Labels field shows matching suggestions',
  decorators: [phoneViewport],
}

export const Closed: Story = {
  name: 'The Labels field shows selected labels with an empty input',
  args: { initialInputValue: '' },
  decorators: [desktopViewport],
}

export const PhoneClosed: Story = {
  name: 'The phone Labels field shows selected labels with an empty input',
  args: { initialInputValue: '' },
  decorators: [phoneViewport],
}

export const Disabled: Story = {
  name: 'The Labels field is disabled and labels cannot be removed',
  args: { disabled: true, initialInputValue: '' },
  decorators: [desktopViewport],
}
