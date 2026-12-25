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
    now: new Date('2026-05-06T12:00:00Z'),
  },
  decorators: [
    (Story, { args }) => (
      <div
        className={`new-session-panel is-pane${args.isMobile === true ? ' is-mobile' : ''}`}
        style={{
          maxHeight: '420px',
          width: args.isMobile === true ? '390px' : '680px',
        }}
      >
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

export const UnevenNamesAndPaths: Story = {
  name: 'Rows with names and paths of different lengths keep their timestamps aligned',
  args: {
    directories: [
      {
        path: '/Users/example/work/api',
        displayPath: '~/work/api',
        source: 'recent',
        lastUsedAt: '2026-05-06T10:00:00Z',
      },
      {
        path: '/Users/example/repositories/example-org/notification-delivery-service',
        displayPath: '~/repositories/example-org/notification-delivery-service',
        source: 'recent',
        lastUsedAt: '2026-04-01T10:00:00Z',
      },
      {
        path: '/Users/example/work/handbook',
        displayPath: '~/work/handbook',
        source: 'repo',
      },
    ],
  },
}

export const PathDoesNotFit: Story = {
  name: 'A path too long for one line is cut off before the timestamp and the Enter key',
  args: {
    directories: [
      {
        path: `/Users/example/${'deeply-nested-folder/'.repeat(6)}example-org/notification-delivery-service`,
        displayPath: `~/${'deeply-nested-folder/'.repeat(6)}example-org/notification-delivery-service`,
        source: 'recent',
        lastUsedAt: '2026-05-06T10:00:00Z',
      },
    ],
  },
}
