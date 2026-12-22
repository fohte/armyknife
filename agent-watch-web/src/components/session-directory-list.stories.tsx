import '#components/new-session-panel.css'
import '#components/new-session.css'

import type { Meta, StoryObj } from '@storybook/react-vite'

import { SessionDirectoryList } from '#components/session-directory-list'
import { exampleSessionDirectories } from '#new-session-story-fixtures.test'

const meta = {
  component: SessionDirectoryList,
  args: {
    activeIndex: 0,
    directories: exampleSessionDirectories,
    idPrefix: 'session-directory',
    isLoading: false,
    onActiveIndexChange: () => undefined,
    onSelect: () => undefined,
    showEnterKey: true,
  },
  decorators: [
    (Story) => (
      <div style={{ maxHeight: '420px', width: '680px' }}>
        <Story />
      </div>
    ),
  ],
} satisfies Meta<typeof SessionDirectoryList>

export default meta
type Story = StoryObj<typeof meta>

export const RecentDirectoryIsHighlighted: Story = {
  name: 'The recent directory list highlights its first row',
}

export const DirectoryQueryHasNoMatches: Story = {
  name: 'The directory list explains when a query has no matches',
  args: { directories: [] },
}

export const DirectoryLoading: Story = {
  name: 'The directory list shows a loading state',
  args: { isLoading: true },
}

export const IPhoneDirectories: Story = {
  name: 'The iPhone directory list hides paths and keeps recent timestamps',
  args: { isMobile: true, showEnterKey: false },
}
