import type { Meta, StoryObj } from '@storybook/react-vite'

import { InboxFilterSavedViews } from '#components/inbox-filter-saved-views'

const meta = {
  component: InboxFilterSavedViews,
  args: {
    views: [
      {
        id: '0',
        name: 'Sample reviews',
        query: 'project:sample-project kind:review',
        count: 3,
        countTone: 'needs-action',
      },
      {
        id: '1',
        name: 'Errors',
        query: 'kind:error',
        count: 1,
        countTone: 'error',
      },
      {
        id: '2',
        name: 'A saved view with a name long enough to be cut off at the end',
        query: 'engine:claude',
        count: 0,
        countTone: null,
      },
    ],
    highlightedRow: 0,
    idPrefix: 'story-view-',
    onSelect: () => undefined,
    onDelete: () => undefined,
  },
  decorators: [
    (Story) => (
      <div style={{ width: '330px', background: 'var(--aw-bg-popover)' }}>
        <Story />
      </div>
    ),
  ],
} satisfies Meta<typeof InboxFilterSavedViews>

export default meta
type Story = StoryObj<typeof meta>

export const FirstRowIsHighlighted: Story = {
  name: 'The first saved view is highlighted as the one Enter picks',
}

export const NoRowIsHighlighted: Story = {
  name: 'Saved views show their counts in status colors with no highlight',
  args: { highlightedRow: null },
}
