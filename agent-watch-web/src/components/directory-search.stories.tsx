import type { Meta, StoryObj } from '@storybook/react-vite'

import { DirectorySearch } from '#components/directory-search'
import { createNewSessionStoryState } from '#new-session-story-fixtures.test'

const meta = {
  component: DirectorySearch,
  args: {
    state: createNewSessionStoryState(),
    now: new Date('2026-05-06T12:00:00Z'),
    onSelect: () => undefined,
  },
  decorators: [
    (Story) => (
      <div style={{ width: 'min(680px, 100%)' }}>
        <Story />
      </div>
    ),
  ],
} satisfies Meta<typeof DirectorySearch>

export default meta
type Story = StoryObj<typeof meta>

export const RecentDirectories: Story = {
  name: 'The empty search box lists recent directories',
}

export const SearchFailed: Story = {
  name: 'The candidate list shows why the search failed',
  args: {
    state: createNewSessionStoryState({
      directories: [],
      directoryError: 'Directories could not be loaded.',
    }),
  },
}

export const Loading: Story = {
  name: 'The candidate list shows that directories are loading',
  args: {
    state: createNewSessionStoryState({ isLoadingDirectories: true }),
  },
}
