import type { Meta, StoryObj } from '@storybook/react-vite'

import { InboxFilterBar } from '#components/inbox-filter-bar'

const meta = {
  component: InboxFilterBar,
  args: {
    filters: [],
    matchingItemCount: 3,
    totalItemCount: 3,
    onFilterQueryChange: () => undefined,
    onOpenFilterDialog: () => undefined,
    onSaveViewOpenChange: () => undefined,
    onSaveViewNameChange: () => undefined,
    onSaveView: () => undefined,
  },
  decorators: [
    (Story) => (
      <div style={{ width: '460px', background: 'var(--aw-bg-inbox)' }}>
        <Story />
      </div>
    ),
  ],
} satisfies Meta<typeof InboxFilterBar>

export default meta
type Story = StoryObj<typeof meta>

export const NoFiltersAreActive: Story = {
  name: 'The filter bar shows the shortcut before filters are set',
}

export const FiltersCanBeSaved: Story = {
  name: 'The filter bar shows active filters and their matching count',
  args: {
    filters: [
      { key: 'project', values: ['web-app'] },
      { key: 'kind', values: ['Question', 'Review'] },
    ],
    matchingItemCount: 3,
    totalItemCount: 6,
  },
}

export const AViewNameIsBeingEntered: Story = {
  name: 'The filter bar shows the field for a saved view name',
  args: {
    filters: [
      { key: 'project', values: ['sample-project'] },
      { key: 'kind', values: ['question', 'review'] },
    ],
    matchingItemCount: 2,
    totalItemCount: 5,
    saveViewOpen: true,
    saveViewName: 'Sample questions',
  },
}
