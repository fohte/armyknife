import '#components/new-session-panel.css'
import '#components/new-session.css'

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
    (Story, { args }) => (
      <div
        className={`new-session-panel is-pane${args.isMobile === true ? ' is-mobile' : ''}`}
        style={{
          width: args.isMobile === true ? '390px' : 'min(680px, 100%)',
        }}
      >
        <div className="new-session-panel-search">
          <Story />
        </div>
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

export const IPhoneRecentDirectories: Story = {
  name: 'The iPhone candidate list shows names and timestamps without paths',
  args: { isMobile: true },
}

const matched = {
  state: createNewSessionStoryState({
    directoryQuery: 'handbook',
    directories: [
      {
        path: '/Users/example/work/handbook',
        displayPath: '~/work/handbook',
        source: 'repo',
      },
    ],
  }),
}

export const MatchesAreHighlighted: Story = {
  name: 'The search highlights what matched in the name and the path',
  args: matched,
}

export const IPhoneMatchesAreHighlighted: Story = {
  name: 'The iPhone search highlights what matched in the name',
  args: { ...matched, isMobile: true },
}
