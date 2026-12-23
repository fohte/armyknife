import type { Meta, StoryObj } from '@storybook/react-vite'
import type { ComponentType } from 'react'

import { IssueFrontmatter } from '#components/review-document-preview/issue-frontmatter'

const viewport = (Story: ComponentType) => (
  <div
    className="session-review-panel"
    data-size="desktop"
    style={{ width: '640px', height: '620px', display: 'flex' }}
  >
    <div style={{ width: '100%', overflow: 'auto', padding: '12px' }}>
      <Story />
    </div>
  </div>
)

const meta = {
  component: IssueFrontmatter,
  args: {
    frontmatter: {
      title: 'Notifications stop after several deliveries',
      labels: ['bug', 'notifications'],
      assignees: ['sample-maintainer'],
      parentIssue: 'example/web-app#390',
      subIssues: ['example/web-app#413', 'example/web-app#414'],
    },
    relatedIssueTitles: {
      'example/web-app#390': 'Retry notifications after a delivery failure',
      'example/web-app#413': 'Retry pending notification deliveries',
      'example/web-app#414': 'Record notification delivery attempts',
    },
    labelSuggestions: [],
    showMilestone: false,
    disabled: false,
    onChange: () => undefined,
  },
  decorators: [viewport],
} satisfies Meta<typeof IssueFrontmatter>

export default meta
type Story = StoryObj<typeof meta>

export const NewIssueFields: Story = {
  name: 'A new issue shows its title and metadata fields without a milestone',
}

export const UnsetMilestone: Story = {
  name: 'An existing issue shows an empty field for an unset milestone',
  args: { showMilestone: true },
}
